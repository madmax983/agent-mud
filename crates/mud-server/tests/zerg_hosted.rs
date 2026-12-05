//! P4's exit (ADR 0023): one world runs local and zerg-hosted minds side
//! by side, and a destroy only files a request that waits for the owner.
//! zerg here is a fake on loopback. No test reaches a real Sprite.

#[cfg(test)]
mod hosted {
    use std::sync::{Arc, Mutex};

    use axum::Json;
    use axum::Router;
    use axum::extract::{Path, State};
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::{IntoResponse, Response};
    use axum::routing::{post, put};
    use mud_mcp::TokenRegistry;
    use mud_server::config::{MudConfig, Runtime};
    use mud_server::minds::build_in;
    use mud_supervisor::gate::Gate;
    use mud_supervisor::mind::{MudTools, WakeContext};
    use mud_supervisor::router::Priority;
    use mud_world::{EntityId, Game, ManualClock, Seq, World, WorldPack};
    use serde_json::{Value, json};

    const APP_TOKEN: &str = "zapp.crypt.app-secret";
    const UPSTREAM: &str = "upstream-secret";

    type Calls = Arc<Mutex<Vec<String>>>;

    fn ok(h: &HeaderMap) -> bool {
        h.get("authorization").and_then(|v| v.to_str().ok()) == Some(&format!("Bearer {APP_TOKEN}"))
    }

    async fn put_agent(State(c): State<Calls>, Path(a): Path<String>, h: HeaderMap) -> Response {
        if !ok(&h) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        c.lock().unwrap().push(format!("PUT {a}"));
        (StatusCode::ACCEPTED, Json(json!({ "state": "ready" }))).into_response()
    }

    async fn get_agent(State(c): State<Calls>, Path(a): Path<String>) -> Response {
        c.lock().unwrap().push(format!("GET {a}"));
        Json(json!({ "state": "ready" })).into_response()
    }

    async fn delete_agent(State(c): State<Calls>, Path(a): Path<String>) -> Response {
        c.lock().unwrap().push(format!("DELETE {a}"));
        (StatusCode::ACCEPTED, Json(json!({ "id": "d-1" }))).into_response()
    }

    async fn owner(
        State(c): State<Calls>,
        Path(a): Path<String>,
        Json(b): Json<Value>,
    ) -> Response {
        c.lock().unwrap().push(format!("OWNER {a} {}", b["kind"]));
        Json(json!({ "kind": "reply", "text": "Torin nods." })).into_response()
    }

    async fn fake_zerg(calls: Calls) -> String {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let app = Router::new()
            .route(
                "/apps/v1/agents/{agent}",
                put(put_agent).get(get_agent).delete(delete_agent),
            )
            .route("/apps/v1/agents/{agent}/owner", post(owner))
            .with_state(calls);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        url
    }

    fn env(name: &str) -> Option<String> {
        match name {
            "ZERG_APP_TOKEN" => Some(APP_TOKEN.into()),
            "MUD_ZERG_UPSTREAM_TOKEN" => Some(UPSTREAM.into()),
            _ => None,
        }
    }

    fn hosted(url: &str) -> MudConfig {
        let mut cfg = MudConfig::default();
        cfg.zerg.url = Some(url.to_owned());
        cfg.zerg.app = "crypt".into();
        cfg.zerg.entities = vec!["torin".into()];
        cfg
    }

    fn ctx(entity: &EntityId) -> WakeContext {
        WakeContext {
            entity: entity.clone(),
            name: "Torin".into(),
            priority: Priority::Booked,
            reason: "booked wake".into(),
            events: Vec::new(),
            event_views: Vec::new(),
            look: json!({ "title": "The Forge" }),
            you: Value::Null,
            macro_tick: false,
            macro_ticks: 0,
            login: false,
            wake_id: "wake-1".into(),
            now_ms: 1,
            goals: Vec::new(),
            steward: Vec::new(),
            lore: Vec::new(),
            booked: Vec::new(),
        }
    }

    #[tokio::test]
    async fn local_and_zerg_hosted_minds_share_one_world() {
        let calls = Calls::default();
        let url = fake_zerg(Arc::clone(&calls)).await;
        let pack = Arc::new(WorldPack::crypt_v01().unwrap());
        let tokens = TokenRegistry::new();
        let minds = build_in(&hosted(&url), &pack, &tokens, &|_| Seq(5), None, &env).unwrap();
        let torin = EntityId::from("torin");
        assert_eq!(minds.by_entity[&torin].kind(), "zerg");
        assert_eq!(minds.by_entity[&EntityId::from("marta")].kind(), "scripted");
        assert_eq!(minds.zerg.len(), 1);
        assert!(minds.littleguy.is_empty());
        // zerg's gateway acts as Torin on /mcp, and only as Torin.
        let (_, who) = tokens.resolve_forwarded(UPSTREAM, "crypt-torin").unwrap();
        assert_eq!(who, torin);
        assert_eq!(tokens.resolve_forwarded(UPSTREAM, "crypt-marta"), None);
        assert_eq!(tokens.resolve_forwarded(APP_TOKEN, "crypt-torin"), None);
        // A wake reaches lg through zerg's owner relay.
        let game = Game::new(
            World::new(Arc::clone(&pack), 1),
            None,
            Arc::new(ManualClock::new(1)),
        );
        let tools = MudTools::new(
            Arc::clone(&game),
            Gate::new(Arc::clone(&game), 1, 0.0),
            torin.clone(),
        );
        let reply = minds.by_entity[&torin]
            .wake(ctx(&torin), tools)
            .await
            .unwrap();
        assert_eq!(reply.text.as_deref(), Some("Torin nods."));
        // A destroy files a request in zerg and destroys nothing here.
        assert_eq!(
            minds.zerg[0].request_destroy(&torin).await.unwrap(),
            Some("d-1".into())
        );
        assert_eq!(
            *calls.lock().unwrap(),
            [
                "PUT crypt-torin",
                "OWNER crypt-torin \"chat\"",
                "DELETE crypt-torin"
            ]
        );
    }

    #[test]
    fn a_hosted_mind_needs_its_secrets_and_a_fit_entity() {
        let pack = WorldPack::crypt_v01().unwrap();
        let cfg = hosted("http://127.0.0.1:9");
        let none = |_: &str| None;
        let e = build_in(&cfg, &pack, &TokenRegistry::new(), &|_| Seq(0), None, &none)
            .unwrap_err()
            .to_string();
        assert!(e.contains("ZERG_APP_TOKEN"), "{e}");
        let mut odd = cfg.clone();
        odd.zerg.entities = vec!["nobody".into()];
        let e = build_in(&odd, &pack, &TokenRegistry::new(), &|_| Seq(0), None, &env)
            .unwrap_err()
            .to_string();
        assert!(e.contains("not in the cast"), "{e}");
        let mut ambient = cfg.clone();
        ambient.zerg.entities = vec!["guard_01".into()];
        let e = build_in(
            &ambient,
            &pack,
            &TokenRegistry::new(),
            &|_| Seq(0),
            None,
            &env,
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("persistent and turing"), "{e}");
        let mut tier = MudConfig::default();
        tier.minds.ambient = Runtime::Zerg;
        let e = build_in(&tier, &pack, &TokenRegistry::new(), &|_| Seq(0), None, &env)
            .unwrap_err()
            .to_string();
        assert!(e.contains("not ambient"), "{e}");
        let mut no_url = cfg;
        no_url.zerg.url = None;
        let e = build_in(
            &no_url,
            &pack,
            &TokenRegistry::new(),
            &|_| Seq(0),
            None,
            &env,
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("[zerg] url"), "{e}");
        assert!(!e.contains("secret"));
    }

    #[test]
    fn a_tier_on_zerg_hosts_every_entity_of_it() {
        let pack = WorldPack::crypt_v01().unwrap();
        let mut cfg = hosted("http://127.0.0.1:9");
        cfg.zerg.entities.clear();
        cfg.minds.persistent = Runtime::Zerg;
        let tokens = TokenRegistry::new();
        let minds = build_in(&cfg, &pack, &tokens, &|_| Seq(0), None, &env).unwrap();
        let mut hosted: Vec<_> = minds.zerg[0].agents().into_keys().collect();
        hosted.sort();
        assert_eq!(hosted, ["crypt-marta", "crypt-torin", "crypt-vich"]);
        assert_eq!(
            minds.by_entity[&EntityId::from("pc_kestrel")].kind(),
            "scripted"
        );
    }
}
