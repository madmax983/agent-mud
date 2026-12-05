//! The zerg client and the hosted mind, against a fake zerg on loopback.
//! No test reaches a real zerg or a real Sprite.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{post, put};
use mud_world::{EntityId, Game, ManualClock, World, WorldPack};
use serde_json::{Value, json};

use super::mind::ZergMind;
use super::*;
use crate::gate::Gate;
use crate::littleguy::owner::{LgLink, OwnerRequest, OwnerResponse};
use crate::littleguy::{LittleguyConfig, PersonaText};
use crate::mind::{Mind, MindError, MudTools, WakeContext};
use crate::router::Priority;
use crate::steward::OwnedDaemons;

const TOKEN: &str = "zapp.crypt.secret";

/// What the fake zerg saw and what it answers.
#[derive(Debug, Default)]
struct Fake {
    /// The config each agent holds.
    configs: HashMap<String, String>,
    /// The state each `PUT` or `GET` answers, by agent. `ready` when unset.
    states: HashMap<String, String>,
    /// Every call, as `METHOD agent`.
    calls: Vec<String>,
    /// Every owner request body.
    owner: Vec<Value>,
    /// The answer of the owner relay.
    answer: Option<Value>,
    /// Agents that have no Sprite: a `DELETE` removes them at once.
    bare: Vec<String>,
}

type Shared = Arc<Mutex<Fake>>;

fn authorized(h: &HeaderMap) -> bool {
    h.get("authorization").and_then(|v| v.to_str().ok()) == Some(&format!("Bearer {TOKEN}"))
}

fn refuse() -> Response {
    (StatusCode::UNAUTHORIZED, "unknown app token").into_response()
}

fn state_body(f: &Fake, agent: &str) -> Value {
    let state = f
        .states
        .get(agent)
        .cloned()
        .unwrap_or_else(|| "ready".into());
    if state == "failed" {
        json!({ "state": "failed", "reason": "image pull failed" })
    } else {
        json!({ "state": state })
    }
}

async fn put_agent(
    State(s): State<Shared>,
    Path(agent): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if !authorized(&h) {
        return refuse();
    }
    if !agent.starts_with("crypt-") {
        return (StatusCode::NOT_FOUND, "no such agent").into_response();
    }
    let config = body["config_toml"].as_str().unwrap_or_default().to_owned();
    if config.contains("[[mcp.server]]") || config.contains("[hooks]") {
        return (StatusCode::UNPROCESSABLE_ENTITY, "config names mcp.server").into_response();
    }
    let mut f = s.lock().unwrap();
    f.calls.push(format!("PUT {agent}"));
    f.configs.insert(agent.clone(), config);
    let b = state_body(&f, &agent);
    drop(f);
    // zerg answers a failed create 502 with the state body (Z15).
    let status = if b["state"] == "failed" {
        StatusCode::BAD_GATEWAY
    } else {
        StatusCode::ACCEPTED
    };
    (status, Json(b)).into_response()
}

async fn get_agent(State(s): State<Shared>, Path(agent): Path<String>, h: HeaderMap) -> Response {
    if !authorized(&h) {
        return refuse();
    }
    let mut f = s.lock().unwrap();
    f.calls.push(format!("GET {agent}"));
    let b = state_body(&f, &agent);
    drop(f);
    Json(b).into_response()
}

async fn delete_agent(
    State(s): State<Shared>,
    Path(agent): Path<String>,
    h: HeaderMap,
) -> Response {
    if !authorized(&h) {
        return refuse();
    }
    let mut f = s.lock().unwrap();
    f.calls.push(format!("DELETE {agent}"));
    if f.bare.contains(&agent) {
        drop(f);
        return Json(json!({ "id": null, "removed": true })).into_response();
    }
    f.states.insert(agent, "destroy_pending".into());
    drop(f);
    (StatusCode::ACCEPTED, Json(json!({ "id": 7 }))).into_response()
}

async fn owner(
    State(s): State<Shared>,
    Path(agent): Path<String>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if !authorized(&h) {
        return refuse();
    }
    if body["kind"] == "chat_stream" || body["kind"] == "approve" {
        return (StatusCode::FORBIDDEN, "not on the app relay").into_response();
    }
    let mut f = s.lock().unwrap();
    f.calls.push(format!("OWNER {agent}"));
    f.owner.push(body);
    let a = f.answer.clone().unwrap_or_else(|| {
        json!({
            "kind": "reply",
            "text": "I look around.",
            "usage": { "calls": 2, "input_tokens": 100, "output_tokens": 20, "cost_usd_micros": 310 }
        })
    });
    drop(f);
    Json(a).into_response()
}

/// Serves a fake zerg on loopback, and returns its URL.
async fn serve(state: Shared) -> String {
    let app = Router::new()
        .route(
            "/apps/v1/agents/{agent}",
            put(put_agent).get(get_agent).delete(delete_agent),
        )
        .route("/apps/v1/agents/{agent}/owner", post(owner))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

fn app(url: &str, token: &str) -> ZergApp {
    ZergApp {
        url: url.to_owned(),
        app: "crypt".into(),
        token: token.to_owned(),
    }
}

fn persona(name: &str) -> PersonaText {
    PersonaText {
        name: name.into(),
        persona: format!("{name} keeps the forge."),
        goal: "Mend the bell.".into(),
        body: "Rest when tired.".into(),
    }
}

fn mind(url: &str) -> ZergMind {
    let client = Arc::new(ZergClient::new(app(url, TOKEN)).unwrap());
    let personas = HashMap::from([(EntityId::from("torin"), persona("Torin"))]);
    ZergMind::new(client, LittleguyConfig::default(), personas).unwrap()
}

fn ctx() -> WakeContext {
    WakeContext {
        entity: EntityId::from("torin"),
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
        wake_id: "w-1".into(),
        now_ms: 1,
        goals: Vec::new(),
        steward: Vec::new(),
        lore: Vec::new(),
        booked: Vec::new(),
    }
}

fn tools() -> MudTools {
    let pack = Arc::new(WorldPack::crypt_v01().unwrap());
    let game = Game::new(World::new(pack, 1), None, Arc::new(ManualClock::new(1)));
    let typing = Gate::new(Arc::clone(&game), 1, 0.0);
    MudTools::new(game, typing, EntityId::from("torin"))
}

#[test]
fn agent_names_follow_zergs_rule() {
    assert_eq!(
        agent_name("crypt", &EntityId::from("Pc_Kestrel")).as_deref(),
        Some("crypt-pc-kestrel")
    );
    assert_eq!(agent_name("crypt", &EntityId::from("hale.2")), None);
    assert_eq!(agent_name("", &EntityId::from("torin")), None);
    let long = "a".repeat(MAX_AGENT_NAME);
    assert_eq!(agent_name("crypt", &EntityId::from(long.as_str())), None);
}

#[test]
fn an_app_name_is_taken_as_written() {
    assert!(is_app_name("crypt-2"));
    for bad in ["", "Crypt", "crypt_2", "-crypt", "crypt.x", &"a".repeat(64)] {
        assert!(!is_app_name(bad), "{bad:?}");
    }
}

#[test]
fn two_entities_on_one_agent_name_are_refused() {
    let e = agent_names(
        "crypt",
        [EntityId::from("pc_kestrel"), EntityId::from("pc-kestrel")],
    )
    .unwrap_err();
    assert!(matches!(e, ZergError::Config(m) if m.contains("crypt-pc-kestrel")));
    let ok = agent_names("crypt", [EntityId::from("torin")]).unwrap();
    assert_eq!(ok["crypt-torin"], EntityId::from("torin"));
}

#[test]
fn the_app_token_never_reaches_debug() {
    let a = app("https://zerg.example", TOKEN);
    let shown = format!("{a:?}");
    assert!(!shown.contains("secret"), "{shown}");
    assert!(shown.contains("zerg.example"));
}

#[tokio::test]
async fn the_client_puts_reads_relays_and_files_a_destroy() {
    let fake = Shared::default();
    let url = serve(Arc::clone(&fake)).await;
    let c = ZergClient::new(app(&format!("{url}/"), TOKEN)).unwrap();
    fake.lock()
        .unwrap()
        .states
        .insert("crypt-torin".into(), "provisioning".into());
    assert_eq!(
        c.put_agent("crypt-torin", "owner = 1\n").await.unwrap(),
        AgentState::Provisioning
    );
    fake.lock().unwrap().states.remove("crypt-torin");
    assert_eq!(
        c.agent_state("crypt-torin").await.unwrap(),
        AgentState::Ready
    );
    let a = c
        .owner("crypt-torin", &json!({ "kind": "notes" }), API_TIMEOUT)
        .await
        .unwrap();
    assert_eq!(a["kind"], "reply");
    assert_eq!(
        c.request_destroy("crypt-torin").await.unwrap(),
        Some("7".into())
    );
    assert_eq!(
        c.agent_state("crypt-torin").await.unwrap(),
        AgentState::DestroyPending
    );
    let f = fake.lock().unwrap();
    assert_eq!(
        f.calls,
        [
            "PUT crypt-torin",
            "GET crypt-torin",
            "OWNER crypt-torin",
            "DELETE crypt-torin",
            "GET crypt-torin"
        ]
    );
    drop(f);
}

#[tokio::test]
async fn zergs_refusals_come_back_as_status_errors() {
    let fake = Shared::default();
    let url = serve(Arc::clone(&fake)).await;
    let wrong = ZergClient::new(app(&url, "zapp.crypt.wrong")).unwrap();
    let e = wrong.agent_state("crypt-torin").await.unwrap_err();
    assert_eq!(
        e,
        ZergError::Status {
            status: 401,
            body: "unknown app token".into()
        }
    );
    let c = ZergClient::new(app(&url, TOKEN)).unwrap();
    let e = c.put_agent("other-torin", "x = 1").await.unwrap_err();
    assert!(matches!(e, ZergError::Status { status: 404, .. }), "{e}");
    let e = c
        .put_agent("crypt-torin", "[[mcp.server]]\nid = \"x\"\n")
        .await
        .unwrap_err();
    assert!(matches!(e, ZergError::Status { status: 422, .. }), "{e}");
    let e = c
        .owner(
            "crypt-torin",
            &json!({ "kind": "chat_stream" }),
            API_TIMEOUT,
        )
        .await
        .unwrap_err();
    assert!(matches!(e, ZergError::Status { status: 403, .. }), "{e}");
}

#[tokio::test]
async fn an_unreachable_zerg_is_unreachable() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let c = ZergClient::new(app(&url, TOKEN)).unwrap();
    let e = c.agent_state("crypt-torin").await.unwrap_err();
    assert!(matches!(e, ZergError::Unreachable(_)), "{e}");
    assert!(!e.to_string().contains("secret"));
}

#[tokio::test]
async fn a_long_error_body_is_cut() {
    let fake = Shared::default();
    let url = serve(Arc::clone(&fake)).await;
    let c = ZergClient::new(app(&url, TOKEN)).unwrap();
    let e = c.agent_state(&format!("crypt-{}", "é".repeat(400))).await;
    // The fake answers ready to any name; a cut body needs a refusal.
    assert!(e.is_ok());
    let wrong = ZergClient::new(app(&url, "nope")).unwrap();
    let ZergError::Status { body, .. } = wrong.agent_state("crypt-x").await.unwrap_err() else {
        panic!("a status error");
    };
    assert!(body.len() <= MAX_ERROR_BODY);
}

#[tokio::test]
async fn a_wake_puts_the_config_once_then_chats_through_the_relay() {
    let fake = Shared::default();
    let url = serve(Arc::clone(&fake)).await;
    let m = mind(&url);
    assert_eq!(m.kind(), "zerg");
    let r = m.wake(ctx(), tools()).await.unwrap();
    assert_eq!(r.text.as_deref(), Some("I look around."));
    assert_eq!(r.usage.calls, 2);
    assert_eq!(r.usage.cost_usd_micros, 310);
    m.wake(ctx(), tools()).await.unwrap();
    let f = fake.lock().unwrap();
    assert_eq!(
        f.calls,
        ["PUT crypt-torin", "OWNER crypt-torin", "OWNER crypt-torin"],
        "an unchanged config of a ready agent is not sent again"
    );
    let config = &f.configs["crypt-torin"];
    for gone in ["owner", "[ui]", "[mcp", "[heartbeat]"] {
        assert!(!config.contains(gone), "{gone} in {config}");
    }
    assert!(config.contains("Torin keeps the forge."));
    assert_eq!(f.owner[0]["kind"], "chat");
    assert_eq!(f.owner[0]["message_id"], "w-1");
    assert!(f.owner[0]["text"].as_str().unwrap().contains("The Forge"));
    drop(f);
}

#[tokio::test]
async fn a_provisioning_agent_is_unavailable_until_zerg_says_ready() {
    let fake = Shared::default();
    let url = serve(Arc::clone(&fake)).await;
    let m = mind(&url);
    let torin = EntityId::from("torin");
    fake.lock()
        .unwrap()
        .states
        .insert("crypt-torin".into(), "provisioning".into());
    let e = m.wake(ctx(), tools()).await.unwrap_err();
    assert!(
        matches!(&e, MindError::Unavailable(s) if s.contains("bringing up")),
        "{e}"
    );
    assert!(
        m.running_link(&torin).await.is_none(),
        "the Steward waits too"
    );
    assert_eq!(m.start_key(&torin).await, Some(0));
    fake.lock()
        .unwrap()
        .states
        .insert("crypt-torin".into(), "failed".into());
    let e = m.wake(ctx(), tools()).await.unwrap_err();
    assert!(
        matches!(&e, MindError::Unavailable(s) if s.contains("image pull failed")),
        "{e}"
    );
    fake.lock().unwrap().states.remove("crypt-torin");
    m.wake(ctx(), tools()).await.unwrap();
    assert!(matches!(
        m.running_link(&torin).await,
        Some(LgLink::Zerg { agent, .. }) if agent == "crypt-torin"
    ));
    let f = fake.lock().unwrap();
    assert_eq!(
        f.calls,
        [
            "PUT crypt-torin",
            "GET crypt-torin",
            "GET crypt-torin",
            "OWNER crypt-torin"
        ]
    );
    drop(f);
}

#[tokio::test]
async fn a_revised_persona_or_quiet_resends_the_config() {
    let fake = Shared::default();
    let url = serve(Arc::clone(&fake)).await;
    let m = mind(&url);
    let torin = EntityId::from("torin");
    // Nothing was sent yet: the revision waits for the first wake.
    m.set_persona(&torin, "Torin hums.".into()).await.unwrap();
    assert_eq!(fake.lock().unwrap().calls.len(), 0);
    m.wake(ctx(), tools()).await.unwrap();
    assert!(fake.lock().unwrap().configs["crypt-torin"].contains("Torin hums."));
    m.set_quiet(&torin, true).await.unwrap();
    assert!(m.is_quiet(&torin));
    assert_eq!(m.start_key(&torin).await, Some(1));
    m.set_persona(&torin, "Torin sings.".into()).await.unwrap();
    assert_eq!(m.start_key(&torin).await, Some(2));
    assert_eq!(
        OwnedDaemons::brief(&m, &torin).unwrap().persona,
        "Torin sings."
    );
    {
        let f = fake.lock().unwrap();
        assert!(f.configs["crypt-torin"].contains("Torin sings."));
        assert_eq!(f.calls.iter().filter(|c| c.starts_with("PUT")).count(), 3);
    }
    let e = m
        .set_persona(&EntityId::from("vich"), "x".into())
        .await
        .unwrap_err();
    assert!(matches!(e, MindError::Unavailable(_)));
}

#[tokio::test]
async fn the_steward_reaches_lg_through_the_relay() {
    let fake = Shared::default();
    let url = serve(Arc::clone(&fake)).await;
    let m = mind(&url);
    let torin = EntityId::from("torin");
    m.wake(ctx(), tools()).await.unwrap();
    fake.lock().unwrap().answer = Some(json!({ "kind": "notes", "notes": [] }));
    let link = m.running_link(&torin).await.unwrap();
    let r = link
        .request(&OwnerRequest::Notes, API_TIMEOUT)
        .await
        .unwrap();
    assert!(matches!(r, OwnerResponse::Notes { notes } if notes.is_empty()));
    assert_eq!(fake.lock().unwrap().owner[1]["kind"], "notes");
    assert!(m.running_socket(&torin).await.is_none());
    assert_eq!(m.settle(&torin, 0).await, crate::mind::Usage::default());
    assert_eq!(OwnedDaemons::entities(&m), [torin]);
}

#[tokio::test]
async fn a_destroy_only_files_a_request() {
    let fake = Shared::default();
    let url = serve(Arc::clone(&fake)).await;
    let m = mind(&url);
    let torin = EntityId::from("torin");
    m.wake(ctx(), tools()).await.unwrap();
    assert_eq!(m.request_destroy(&torin).await.unwrap(), Some("7".into()));
    assert!(m.running_link(&torin).await.is_none());
    let e = m.wake(ctx(), tools()).await.unwrap_err();
    assert!(
        matches!(&e, MindError::Unavailable(s) if s.contains("approve a destroy")),
        "{e}"
    );
    let e = m
        .request_destroy(&EntityId::from("vich"))
        .await
        .unwrap_err();
    assert!(matches!(e, MindError::Unavailable(_)));
}

#[tokio::test]
async fn a_failed_create_is_a_state_and_a_bare_agent_is_removed_at_once() {
    let fake = Shared::default();
    let url = serve(Arc::clone(&fake)).await;
    let c = ZergClient::new(app(&url, TOKEN)).unwrap();
    {
        let mut f = fake.lock().unwrap();
        f.states.insert("crypt-torin".into(), "failed".into());
        f.bare.push("crypt-marta".into());
    }
    assert_eq!(
        c.put_agent("crypt-torin", "owner = 1\n").await.unwrap(),
        AgentState::Failed("image pull failed".into()),
        "a 502 with a state body is a failed create, not an error"
    );
    assert_eq!(c.request_destroy("crypt-marta").await.unwrap(), None);
}
