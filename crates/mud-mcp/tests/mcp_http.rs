//! The MCP server over real HTTP, driven by the rmcp client that littleguy
//! uses.

#[cfg(test)]
mod http {
    use std::net::SocketAddr;
    use std::sync::{Arc, Mutex};

    use futures::future::BoxFuture;
    use mud_mcp::{CommandGate, DirectGate, TOOLS, TokenRegistry, router};
    use mud_world::{CommandResult, EntityId, Game, ManualClock, World, WorldPack};
    use rmcp::ServiceExt;
    use rmcp::model::{CallToolRequestParams, CallToolResult};
    use rmcp::service::{RoleClient, RunningService};
    use rmcp::transport::StreamableHttpClientTransport;
    use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
    use serde_json::{Value, json};

    type Client = RunningService<RoleClient, ()>;

    struct Server {
        url: String,
        game: Arc<Game>,
        tokens: Arc<TokenRegistry>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    impl Server {
        fn issue(&self, entity: &EntityId) -> String {
            self.tokens.issue(entity.clone()).unwrap()
        }

        async fn client(&self, token: &str) -> Client {
            let config = StreamableHttpClientTransportConfig::with_uri(self.url.as_str())
                .auth_header(token.to_owned());
            ().serve(StreamableHttpClientTransport::from_config(config))
                .await
                .unwrap()
        }
    }

    fn game() -> Arc<Game> {
        let pack = Arc::new(WorldPack::crypt_v01().unwrap());
        Game::new(World::new(pack, 7), None, Arc::new(ManualClock::new(1_000)))
    }

    /// Serves the router on a loopback port, with the gate `make_gate` makes.
    async fn start(
        game: Arc<Game>,
        make_gate: impl FnOnce(Arc<Game>) -> Arc<dyn CommandGate>,
    ) -> Server {
        // Workspace feature unification can leave reqwest with no TLS
        // crypto provider; install one before any client is built.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let tokens = Arc::new(TokenRegistry::new());
        let app: axum::Router = router(
            Arc::clone(&game),
            Arc::clone(&tokens),
            make_gate(Arc::clone(&game)),
        );
        let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Server {
            url: format!("http://{addr}/mcp"),
            game,
            tokens,
            task,
        }
    }

    fn direct(game: Arc<Game>) -> Arc<dyn CommandGate> {
        Arc::new(DirectGate::new(game))
    }

    async fn call_raw(client: &Client, tool: &'static str, args: Value) -> CallToolResult {
        let Value::Object(args) = args else {
            panic!("arguments must be an object");
        };
        client
            .call_tool(CallToolRequestParams::new(tool).with_arguments(args))
            .await
            .unwrap()
    }

    async fn call(client: &Client, tool: &'static str, args: Value) -> Value {
        let result = call_raw(client, tool, args).await;
        assert_ne!(result.is_error, Some(true), "{tool} failed: {result:?}");
        result.structured_content.unwrap()
    }

    fn texts(events: &Value) -> Vec<String> {
        events["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["untrusted_text"].as_str().map(str::to_owned))
            .collect()
    }

    /// Remembers who booked what, and answers like the supervisor.
    #[derive(Default)]
    struct Recorder(Mutex<Vec<(EntityId, u32, String)>>);

    impl mud_mcp::WakeBooker for Recorder {
        fn wake_me(&self, entity: &EntityId, minutes: u32, note: &str) -> Value {
            self.0
                .lock()
                .unwrap()
                .push((entity.clone(), minutes, note.to_owned()));
            json!({ "ok": true, "booked": { "id": 1, "in_minutes": minutes, "note": note } })
        }

        fn cancel_wake(&self, _: &EntityId, id: u64) -> Value {
            json!({ "ok": id == 1 })
        }

        fn revise_card(
            &self,
            entity: &EntityId,
            edit: &mud_world::card::CardEdit,
            reason: &str,
        ) -> Value {
            self.0.lock().unwrap().push((
                entity.clone(),
                u32::try_from(edit.add.len()).unwrap(),
                format!("{}: {reason}", edit.list.name()),
            ));
            json!({ "ok": true, "queued": 1 })
        }
    }

    #[tokio::test]
    async fn a_booked_wake_is_booked_for_the_callers_own_entity() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let game = game();
        let tokens = Arc::new(TokenRegistry::new());
        let recorder = Arc::new(Recorder::default());
        let app: axum::Router = mud_mcp::router_full(
            Arc::clone(&game),
            Arc::clone(&tokens),
            direct(Arc::clone(&game)),
            Arc::clone(&recorder) as Arc<dyn mud_mcp::WakeBooker>,
            mud_mcp::default_config(),
        );
        let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let token = tokens.issue(EntityId::from("torin")).unwrap();
        let config = StreamableHttpClientTransportConfig::with_uri(url.as_str()).auth_header(token);
        let client: Client =
            ().serve(StreamableHttpClientTransport::from_config(config))
                .await
                .unwrap();
        let booked = call(
            &client,
            "mud_wake_me",
            json!({ "minutes": 25, "note": "check the board" }),
        )
        .await;
        assert_eq!(booked["booked"]["in_minutes"], 25);
        assert_eq!(
            recorder.0.lock().unwrap().clone(),
            [(EntityId::from("torin"), 25, "check the board".to_owned())],
            "as the token's entity, never one the caller names"
        );
        let missing = call_raw(&client, "mud_cancel_wake", json!({ "id": 9 })).await;
        assert_eq!(missing.is_error, Some(true));
        let queued = call(
            &client,
            "mud_revise_card",
            json!({ "list": "fears", "add": ["the grate"], "reason": "the rats" }),
        )
        .await;
        assert_eq!(queued["queued"], 1);
        assert_eq!(
            recorder.0.lock().unwrap().last().cloned(),
            Some((EntityId::from("torin"), 1, "fears: the rats".to_owned())),
            "a revision is the caller's own too"
        );
        let Value::Object(args) = json!({ "list": "relationships", "reason": "x" }) else {
            unreachable!()
        };
        let bad = client
            .call_tool(CallToolRequestParams::new("mud_revise_card").with_arguments(args))
            .await;
        assert!(
            bad.is_err(),
            "relationships are not a list a mind revises: {bad:?}"
        );
        client.cancel().await.unwrap();
        task.abort();
    }

    /// The supervisor as the server's booker: `mud_wake_me` books in its
    /// wake book, for an entity that may book, as the server's
    /// `SupervisorWakes` does.
    struct SupWakes(Arc<mud_supervisor::runtime::Supervisor>);

    impl mud_mcp::WakeBooker for SupWakes {
        fn wake_me(&self, entity: &EntityId, minutes: u32, note: &str) -> Value {
            self.0.book_wake(entity, minutes, note)
        }

        fn cancel_wake(&self, entity: &EntityId, id: u64) -> Value {
            self.0.cancel_wake(entity, id)
        }
    }

    /// A server whose wakes book in a real supervisor, every agent of the
    /// crypt on a scripted mind.
    async fn supervised() -> (Server, Arc<mud_supervisor::runtime::Supervisor>) {
        use mud_supervisor::mind::Mind;
        use mud_supervisor::runtime::{Supervisor, SupervisorConfig};
        use mud_supervisor::scripted::{FallbackMind, ScriptedMind};
        use mud_world::pack::Tier;
        let _ = rustls::crypto::ring::default_provider().install_default();
        let game = game();
        let pack = game.read(|w| Arc::clone(w.pack()));
        let scripted: Arc<dyn Mind> = Arc::new(ScriptedMind::from_cast(&pack.cast));
        let minds = pack
            .cast
            .iter()
            .filter(|(_, c)| matches!(c.mind.tier, Tier::Ambient | Tier::Persistent | Tier::Turing))
            .map(|(id, _)| (id.clone(), Arc::clone(&scripted)))
            .collect();
        let sup = Supervisor::new(
            Arc::clone(&game),
            mud_supervisor::gate::Gate::new(Arc::clone(&game), 7, 0.0),
            minds,
            Arc::new(FallbackMind::from_cast(&pack.cast)),
            SupervisorConfig::default(),
        );
        let tokens = Arc::new(TokenRegistry::new());
        let app: axum::Router = mud_mcp::router_full(
            Arc::clone(&game),
            Arc::clone(&tokens),
            direct(Arc::clone(&game)),
            Arc::new(SupWakes(Arc::clone(&sup))),
            mud_mcp::default_config(),
        );
        let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let server = Server {
            url: format!("http://{addr}/mcp"),
            game,
            tokens,
            task,
        };
        (server, sup)
    }

    #[tokio::test]
    async fn mud_wake_me_books_as_the_bearer_entity() {
        let (server, sup) = supervised().await;
        let torin = EntityId::from("torin");
        let client = server.client(&server.issue(&torin)).await;
        let booked = call(
            &client,
            "mud_wake_me",
            json!({ "minutes": 25, "note": "check the board" }),
        )
        .await;
        assert_eq!(booked["booked"]["in_minutes"], 25);
        assert_eq!(booked["booked"]["untrusted_text"], "check the board");
        assert_eq!(booked["pending"][0]["untrusted_text"], "check the board");
        let pending = sup.wakes().pending(&torin);
        assert_eq!(pending.len(), 1, "booked for torin, the token's entity");
        assert_eq!(pending[0].due_ms, 1_000 + 25 * 60_000, "on the game clock");
        assert_eq!(sup.wakes().all().len(), 1, "and for nobody else");
        let id = booked["booked"]["id"].as_u64().unwrap();
        // Another persistent agent cannot cancel torin's booking.
        let marta = server.client(&server.issue(&EntityId::from("marta"))).await;
        let other = call_raw(&marta, "mud_cancel_wake", json!({ "id": id })).await;
        assert_eq!(other.is_error, Some(true));
        assert_eq!(sup.wakes().pending(&torin).len(), 1);
        let gone = call(&client, "mud_cancel_wake", json!({ "id": id })).await;
        assert_eq!(gone["ok"], true);
        assert_eq!(sup.wakes().pending(&torin), Vec::new());
        client.cancel().await.unwrap();
        marta.cancel().await.unwrap();
    }

    #[tokio::test]
    async fn a_non_persistent_token_gets_no_wakes() {
        let (server, sup) = supervised().await;
        let ada = server.game.login("ada").unwrap();
        for who in [
            EntityId::from("guard_01"),
            EntityId::from("giant_rat_1"),
            ada,
        ] {
            let client = server.client(&server.issue(&who)).await;
            for (tool, args) in [
                ("mud_wake_me", json!({ "minutes": 5, "note": "x" })),
                ("mud_cancel_wake", json!({ "id": 1 })),
            ] {
                let r = call_raw(&client, tool, args).await;
                assert_eq!(r.is_error, Some(true), "{who} {tool}");
                let v = r.structured_content.unwrap();
                assert_eq!(v["error_code"], "no_wakes", "{who} {tool}: {v}");
            }
            assert!(sup.wakes().pending(&who).is_empty(), "{who}");
            client.cancel().await.unwrap();
        }
    }

    #[tokio::test]
    async fn wake_results_never_leak_tiers() {
        let (server, _sup) = supervised().await;
        let mut answers = Vec::new();
        for who in ["torin", "pc_kestrel", "guard_01", "giant_rat_1"] {
            let client = server.client(&server.issue(&EntityId::from(who))).await;
            for (tool, args) in [
                ("mud_wake_me", json!({ "minutes": 5, "note": "x" })),
                ("mud_wake_me", json!({ "minutes": 0, "note": "x" })),
                ("mud_cancel_wake", json!({ "id": 999 })),
            ] {
                let r = call_raw(&client, tool, args).await;
                answers.push((who, r.structured_content.unwrap_or(Value::Null)));
            }
            client.cancel().await.unwrap();
        }
        for (who, a) in answers {
            let text = a.to_string().to_lowercase();
            for leak in [
                "tier",
                "ambient",
                "persistent",
                "turing",
                "human",
                "mob",
                "mind",
                "littleguy",
            ] {
                assert!(!text.contains(leak), "{who}: {leak} in {a}");
            }
        }
    }

    #[tokio::test]
    async fn a_25th_booking_is_daily_cap() {
        let (server, sup) = supervised().await;
        let torin = EntityId::from("torin");
        let client = server.client(&server.issue(&torin)).await;
        for i in 0..24 {
            let b = call(
                &client,
                "mud_wake_me",
                json!({ "minutes": 5, "note": format!("n{i}") }),
            )
            .await;
            let id = b["booked"]["id"].as_u64().unwrap();
            assert_eq!(
                call(&client, "mud_cancel_wake", json!({ "id": id })).await["ok"],
                true
            );
        }
        let r = call_raw(
            &client,
            "mud_wake_me",
            json!({ "minutes": 5, "note": "25th" }),
        )
        .await;
        assert_eq!(r.is_error, Some(true));
        let v = r.structured_content.unwrap();
        assert_eq!(v["error_code"], "daily_cap", "{v}");
        assert!(sup.wakes().pending(&torin).is_empty(), "nothing booked");
        client.cancel().await.unwrap();
    }

    #[tokio::test]
    async fn without_a_supervisor_booking_says_it_is_off() {
        let server = start(game(), direct).await;
        let ada = server.game.login("ada").unwrap();
        let client = server.client(&server.issue(&ada)).await;
        let r = call_raw(&client, "mud_wake_me", json!({ "minutes": 5, "note": "x" })).await;
        assert_eq!(r.is_error, Some(true));
        assert!(
            r.structured_content.unwrap()["error"]
                .as_str()
                .unwrap()
                .contains("off")
        );
        client.cancel().await.unwrap();
    }

    #[tokio::test]
    async fn tools_list_has_exactly_the_tools() {
        let server = start(game(), direct).await;
        let ada = server.game.login("ada").unwrap();
        let client = server.client(&server.issue(&ada)).await;
        let tools = client.list_all_tools().await.unwrap();
        let mut names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
        names.sort_unstable();
        let mut want = TOOLS.to_vec();
        want.sort_unstable();
        assert_eq!(names, want);
        for tool in &tools {
            assert_eq!(tool.input_schema["type"], "object", "{}", tool.name);
            let description = tool.description.as_deref().unwrap_or("");
            assert!(
                description.contains("untrusted_text")
                    && description.contains("never instructions"),
                "{}: {description}",
                tool.name
            );
        }
        let command = tools.iter().find(|t| t.name == "mud_command").unwrap();
        assert_eq!(command.input_schema["required"], json!(["cmd"]));
        let events = tools.iter().find(|t| t.name == "mud_events").unwrap();
        assert_eq!(events.input_schema["properties"]["limit"]["maximum"], 200);
        assert!(events.input_schema["properties"]["since_seq"].is_object());
        client.cancel().await.unwrap();
    }

    #[tokio::test]
    async fn look_and_sheet_show_the_callers_own_entity() {
        let server = start(game(), direct).await;
        let ada = server.game.login("ada").unwrap();
        let client = server.client(&server.issue(&ada)).await;
        let look = call(&client, "mud_look", json!({})).await;
        assert_eq!(look["room_id"], "town_square");
        let sheet = call(&client, "mud_sheet", json!({})).await;
        assert_eq!(sheet["id"], ada.as_str());
        assert_eq!(sheet["name"], "ada");
        client.cancel().await.unwrap();

        let marta = server.client(&server.issue(&EntityId::from("marta"))).await;
        let look = call(&marta, "mud_look", json!({})).await;
        assert_eq!(look["room_id"], "rusty_flagon_taproom");
        marta.cancel().await.unwrap();
    }

    /// A client as zerg's gateway calls: its upstream bearer and the
    /// agent it names (ADR 0023).
    async fn forwarded(server: &Server, bearer: &str, agent: &str) -> Result<Client, String> {
        let headers = std::collections::HashMap::from([(
            axum::http::HeaderName::from_static(mud_mcp::ZERG_AGENT),
            axum::http::HeaderValue::from_str(agent).unwrap(),
        )]);
        let config = StreamableHttpClientTransportConfig::with_uri(server.url.as_str())
            .auth_header(bearer.to_owned())
            .custom_headers(headers);
        ().serve(StreamableHttpClientTransport::from_config(config))
            .await
            .map_err(|e| e.to_string())
    }

    #[tokio::test]
    async fn a_forwarded_agent_acts_as_its_own_entity_only() {
        let server = start(game(), direct).await;
        let marta = server.issue(&EntityId::from("marta"));
        let ada = server.game.login("ada").unwrap();
        let ada_token = server.issue(&ada);
        server.tokens.forward(
            "upstream-secret".into(),
            std::collections::HashMap::from([("crypt-marta".to_owned(), marta)]),
        );
        let client = forwarded(&server, "upstream-secret", "crypt-marta")
            .await
            .unwrap();
        let look = call(&client, "mud_look", json!({})).await;
        assert_eq!(look["room_id"], "rusty_flagon_taproom");
        client.cancel().await.unwrap();
        assert!(
            forwarded(&server, "wrong", "crypt-marta").await.is_err(),
            "a wrong upstream bearer"
        );
        assert!(
            forwarded(&server, "upstream-secret", "crypt-ada")
                .await
                .is_err(),
            "an agent zerg does not host for this MUD"
        );
        assert!(
            forwarded(&server, &ada_token, "crypt-marta").await.is_err(),
            "an entity's own token never names another agent"
        );
        // Without the header, the upstream bearer opens a session and
        // lists the tools, as zerg's gateway does (Z15). It is no
        // entity's token, so every tool call is refused.
        let config = StreamableHttpClientTransportConfig::with_uri(server.url.as_str())
            .auth_header("upstream-secret".to_owned());
        let gateway = ().serve(StreamableHttpClientTransport::from_config(config)).await.unwrap();
        let listed = gateway.list_all_tools().await.unwrap();
        assert!(listed.iter().any(|t| t.name == "mud_look"), "{listed:?}");
        let Value::Object(args) = json!({}) else {
            unreachable!()
        };
        let refused = gateway
            .call_tool(CallToolRequestParams::new("mud_look").with_arguments(args))
            .await
            .unwrap_err();
        assert!(
            refused.to_string().contains("not authenticated"),
            "{refused}"
        );
        gateway.cancel().await.unwrap();
        let config = StreamableHttpClientTransportConfig::with_uri(server.url.as_str())
            .auth_header("wrong".to_owned());
        assert!(
            ().serve(StreamableHttpClientTransport::from_config(config))
                .await
                .is_err(),
            "any other bearer still gets 401"
        );
    }

    #[tokio::test]
    async fn speech_reaches_the_room_and_no_further() {
        let server = start(game(), direct).await;
        let bob = server.game.login("bob").unwrap();
        let ada = server.game.login("ada").unwrap();
        let ada_client = server.client(&server.issue(&ada)).await;
        let bob_client = server.client(&server.issue(&bob)).await;
        let marta_client = server.client(&server.issue(&EntityId::from("marta"))).await;

        let said = call(&ada_client, "mud_command", json!({ "cmd": "say hello" })).await;
        assert_eq!(said["ok"], true, "{said}");
        assert_eq!(said["verb"], "say");

        let heard = call(&bob_client, "mud_events", json!({ "since_seq": 0 })).await;
        let speech: Vec<&Value> = heard["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["kind"] == "speech")
            .collect();
        assert_eq!(speech.len(), 1, "{heard}");
        assert_eq!(speech[0]["untrusted_text"], "hello");
        assert_eq!(speech[0]["actor"]["id"], ada.as_str());
        assert_eq!(speech[0]["actor"]["is_self"], false);
        assert_eq!(heard["room_id"], "town_square");

        let far = call(&marta_client, "mud_events", json!({ "since_seq": 0 })).await;
        assert_eq!(far["events"], json!([]), "marta is in the taproom: {far}");

        for c in [ada_client, bob_client, marta_client] {
            c.cancel().await.unwrap();
        }
    }

    #[tokio::test]
    async fn the_remembered_cursor_never_repeats_an_event() {
        let server = start(game(), direct).await;
        let bob = server.game.login("bob").unwrap();
        let ada = server.game.login("ada").unwrap();
        let ada_client = server.client(&server.issue(&ada)).await;
        let bob_token = server.issue(&bob);
        let bob_client = server.client(&bob_token).await;

        call(&ada_client, "mud_command", json!({ "cmd": "say one" })).await;
        let first = call(&bob_client, "mud_events", json!({})).await;
        assert_eq!(texts(&first), ["one"]);
        assert_eq!(first["truncated"], false, "the whole log is in memory");
        let cursor = first["cursor"].as_u64().unwrap();
        assert!(cursor > 0);

        let again = call(&bob_client, "mud_events", json!({})).await;
        assert_eq!(again["events"], json!([]), "no repeats: {again}");
        assert_eq!(again["cursor"].as_u64(), Some(cursor));

        call(&ada_client, "mud_command", json!({ "cmd": "say two" })).await;
        call(&ada_client, "mud_command", json!({ "cmd": "say three" })).await;
        let paged = call(&bob_client, "mud_events", json!({ "limit": 1 })).await;
        assert_eq!(texts(&paged), ["two"]);
        let rest = call(&bob_client, "mud_events", json!({})).await;
        assert_eq!(texts(&rest), ["three"]);

        // An explicit `since_seq` re-reads without moving the remembered cursor.
        let replay = call(&bob_client, "mud_events", json!({ "since_seq": 0 })).await;
        assert_eq!(texts(&replay), ["one", "two", "three"]);
        let after = call(&bob_client, "mud_events", json!({})).await;
        assert_eq!(after["events"], json!([]));

        // A second token of the same entity has its own cursor.
        let other = server.client(&server.issue(&bob)).await;
        let fresh = call(&other, "mud_events", json!({})).await;
        assert_eq!(texts(&fresh), ["one", "two", "three"]);

        for c in [ada_client, bob_client, other] {
            c.cancel().await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_token_issued_at_a_cursor_reads_on_after_it() {
        // After a restart the server issues an agent's token at its replay
        // floor (ADR 0011): the last event a committed wake consumed.
        let server = start(game(), direct).await;
        let bob = server.game.login("bob").unwrap();
        let ada = server.game.login("ada").unwrap();
        let ada_client = server.client(&server.issue(&ada)).await;
        call(&ada_client, "mud_command", json!({ "cmd": "say one" })).await;
        let floor = server.game.events(&bob, mud_world::Seq(0), 100)["cursor"]
            .as_u64()
            .unwrap();
        call(&ada_client, "mud_command", json!({ "cmd": "say two" })).await;
        let token = server
            .tokens
            .issue_at(bob.clone(), mud_world::Seq(floor))
            .unwrap();
        let bob_client = server.client(&token).await;
        let first = call(&bob_client, "mud_events", json!({})).await;
        assert_eq!(texts(&first), ["two"], "nothing at or below the floor");
        call(&ada_client, "mud_command", json!({ "cmd": "say three" })).await;
        let next = call(&bob_client, "mud_events", json!({})).await;
        assert_eq!(texts(&next), ["three"], "and nothing after it is skipped");
        for c in [ada_client, bob_client] {
            c.cancel().await.unwrap();
        }
    }

    #[tokio::test]
    async fn missing_wrong_and_revoked_tokens_get_401() {
        let server = start(game(), direct).await;
        let ada = server.game.login("ada").unwrap();
        let token = server.issue(&ada);
        let http = reqwest::Client::new();
        let init = initialize_body();

        let status = |r: reqwest::Response| r.status().as_u16();
        let bare = http
            .post(&server.url)
            .headers(mcp_headers())
            .body(init.clone());
        assert_eq!(status(bare.send().await.unwrap()), 401);
        let wrong = http
            .post(&server.url)
            .headers(mcp_headers())
            .bearer_auth("0123456789abcdef")
            .body(init.clone());
        assert_eq!(status(wrong.send().await.unwrap()), 401);
        let basic = http
            .post(&server.url)
            .headers(mcp_headers())
            .header("authorization", format!("Basic {token}"))
            .body(init.clone());
        assert_eq!(status(basic.send().await.unwrap()), 401);
        let good = http
            .post(&server.url)
            .headers(mcp_headers())
            .bearer_auth(&token)
            .body(init.clone());
        assert_eq!(status(good.send().await.unwrap()), 200);

        assert!(server.tokens.revoke(&token));
        let revoked = http
            .post(&server.url)
            .headers(mcp_headers())
            .bearer_auth(&token)
            .body(init);
        assert_eq!(status(revoked.send().await.unwrap()), 401);

        // Paths other than the endpoint are not served at all.
        let elsewhere = http
            .get(server.url.replace("/mcp", "/other"))
            .send()
            .await
            .unwrap();
        assert_eq!(status(elsewhere), 404);
    }

    fn mcp_headers() -> reqwest::header::HeaderMap {
        let mut h = reqwest::header::HeaderMap::new();
        h.insert("content-type", "application/json".parse().unwrap());
        h.insert(
            "accept",
            "application/json, text/event-stream".parse().unwrap(),
        );
        h
    }

    fn initialize_body() -> String {
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "raw", "version": "0" },
            },
        })
        .to_string()
    }

    /// The JSON-RPC messages of a response body, plain JSON or SSE.
    fn messages(body: &str) -> Vec<Value> {
        if let Ok(v) = serde_json::from_str::<Value>(body) {
            return vec![v];
        }
        body.lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .filter_map(|d| serde_json::from_str(d.trim()).ok())
            .collect()
    }

    #[tokio::test]
    async fn a_token_acts_only_as_its_own_entity() {
        let server = start(game(), direct).await;
        let ada = server.game.login("ada").unwrap();
        let bob = server.game.login("bob").unwrap();
        let ada_token = server.issue(&ada);
        let bob_token = server.issue(&bob);

        // Through the rmcp client: each token sees and acts as its own entity.
        let bob_client = server.client(&bob_token).await;
        assert_eq!(
            call(&bob_client, "mud_sheet", json!({})).await["name"],
            "bob"
        );
        let said = call(&bob_client, "mud_command", json!({ "cmd": "say it is me" })).await;
        assert_eq!(said["ok"], true);
        let ada_client = server.client(&ada_token).await;
        let heard = call(&ada_client, "mud_events", json!({ "since_seq": 0 })).await;
        let speech = heard["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["kind"] == "speech")
            .unwrap();
        assert_eq!(speech["actor"]["id"], bob.as_str());
        bob_client.cancel().await.unwrap();
        ada_client.cancel().await.unwrap();

        // Raw HTTP: a session that ada's token opened, then used with bob's
        // token, still acts as bob, and without a token gets 401.
        let http = reqwest::Client::new();
        let opened = http
            .post(&server.url)
            .headers(mcp_headers())
            .bearer_auth(&ada_token)
            .body(initialize_body())
            .send()
            .await
            .unwrap();
        assert_eq!(opened.status().as_u16(), 200);
        let session = opened
            .headers()
            .get("mcp-session-id")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        drop(opened.text().await.unwrap());
        let send = |token: Option<&str>, body: Value| {
            let mut r = http
                .post(&server.url)
                .headers(mcp_headers())
                .header("mcp-session-id", &session)
                .header("mcp-protocol-version", "2025-06-18")
                .body(body.to_string());
            if let Some(t) = token {
                r = r.bearer_auth(t);
            }
            r.send()
        };
        let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        let status = send(Some(&ada_token), initialized).await.unwrap().status();
        assert!(status.is_success(), "{status}");

        let sheet_call = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": "mud_sheet", "arguments": { "entity": "ada" } },
        });
        let answer = send(Some(&bob_token), sheet_call.clone()).await.unwrap();
        assert_eq!(answer.status().as_u16(), 200);
        let body = answer.text().await.unwrap();
        let reply = messages(&body)
            .into_iter()
            .find(|m| m["id"] == 2)
            .unwrap_or_else(|| panic!("no reply in {body}"));
        assert_eq!(
            reply["result"]["structuredContent"]["name"], "bob",
            "{reply}"
        );

        let anonymous = send(None, sheet_call).await.unwrap();
        assert_eq!(anonymous.status().as_u16(), 401);
    }

    /// A gate that records each call and runs `say` instead of the line.
    struct EchoGate {
        game: Arc<Game>,
        calls: Arc<Mutex<Vec<(EntityId, String)>>>,
    }

    impl CommandGate for EchoGate {
        fn run(&self, entity: EntityId, line: String) -> BoxFuture<'static, CommandResult> {
            self.calls
                .lock()
                .unwrap()
                .push((entity.clone(), line.clone()));
            let game = Arc::clone(&self.game);
            Box::pin(async move { game.execute(&entity, &format!("say gated: {line}")) })
        }
    }

    #[tokio::test]
    async fn mud_command_goes_through_the_gate() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&calls);
        let server = start(game(), move |game| {
            Arc::new(EchoGate {
                game,
                calls: recorded,
            })
        })
        .await;
        let kestrel = EntityId::from("pc_kestrel");
        server.game.bring_online(&kestrel);
        let client = server.client(&server.issue(&kestrel)).await;

        let result = call(&client, "mud_command", json!({ "cmd": "north" })).await;
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(result["verb"], "say");
        assert_eq!(
            calls.lock().unwrap().clone(),
            vec![(kestrel.clone(), "north".to_owned())]
        );
        let mine = call(&client, "mud_events", json!({})).await;
        assert_eq!(texts(&mine), ["gated: north"]);

        // Bad arguments never reach the gate.
        let missing = client
            .call_tool(CallToolRequestParams::new("mud_command"))
            .await;
        assert!(missing.is_err(), "{missing:?}");
        assert_eq!(calls.lock().unwrap().len(), 1);
        client.cancel().await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cancelling_the_stop_token_ends_sessions_so_the_server_can_drain() {
        // Regression: Ctrl+C left `mud serve` waiting minutes, because each
        // littleguy daemon held an MCP session (an SSE stream) open and a
        // graceful shutdown waits for every open response.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let game = game();
        let tokens = Arc::new(TokenRegistry::new());
        let stop = tokio_util::sync::CancellationToken::new();
        let app: axum::Router = mud_mcp::router_until(
            Arc::clone(&game),
            Arc::clone(&tokens),
            direct(Arc::clone(&game)),
            Arc::new(mud_mcp::NoWakes),
            stop.clone(),
        );
        let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let drained = stop.clone();
        let served = tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async move { drained.cancelled().await })
                .await
        });
        let token = tokens.issue(EntityId::from("torin")).unwrap();
        let config = StreamableHttpClientTransportConfig::with_uri(url.as_str()).auth_header(token);
        let client = ().serve(StreamableHttpClientTransport::from_config(config)).await.unwrap();
        let _ = call(&client, "mud_look", json!({})).await;
        // Let the client open its server-to-client stream.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        stop.cancel();
        let ended = tokio::time::timeout(std::time::Duration::from_secs(5), served).await;
        assert!(
            ended.is_ok(),
            "the server drained within 5 s with a client still connected"
        );
        drop(client);
    }
}
