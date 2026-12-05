//! The MUD as a zerg app (ADR 0023): the client of zerg's `/apps/v1`
//! routes, and the names of hosted agents.
//!
//! zerg hosts each character as an agent named `<app>-<entity>`. The MUD
//! puts the agent's config, reads its state, sends it lg owner requests
//! through zerg's relay, and files a destroy that waits for the owner. It
//! never holds a Fly or Sprites token, and it never destroys a Sprite.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use mud_world::EntityId;
use serde::Deserialize;
use serde_json::{Value, json};
use thiserror::Error;

pub mod mind;

/// The routes of an app, under zerg's URL.
pub const API: &str = "/apps/v1/agents";

/// The longest agent name zerg takes.
pub const MAX_AGENT_NAME: usize = 128;

/// How long a `PUT` or a `GET` may take.
pub const API_TIMEOUT: Duration = Duration::from_secs(30);

/// The header that names the calling agent on a forwarded gateway call.
pub const AGENT_HEADER: &str = "x-zerg-agent";

/// Where zerg is, and the app the MUD is. The token is a secret: it comes
/// from the environment and never reaches a log.
#[derive(Clone, PartialEq, Eq)]
pub struct ZergApp {
    /// zerg's public URL, such as `https://zerg.example`.
    pub url: String,
    /// The app name zerg registered.
    pub app: String,
    /// The app token, `zapp.<app>.<mac>`.
    pub token: String,
}

impl fmt::Debug for ZergApp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ZergApp")
            .field("url", &self.url)
            .field("app", &self.app)
            .finish_non_exhaustive()
    }
}

/// Whether `b` may appear in an agent name: `a`-`z`, `0`-`9` or `-`.
const fn is_agent_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'
}

/// Whether `app` is a name zerg can register: `a`-`z`, `0`-`9` and `-`,
/// not first, short enough to leave room for an entity.
#[must_use]
pub fn is_app_name(app: &str) -> bool {
    !app.is_empty()
        && app.len() < MAX_AGENT_NAME / 2
        && !app.starts_with('-')
        && app.bytes().all(is_agent_byte)
}

/// The zerg agent name of `entity` in `app`: `<app>-<entity>`, lower case,
/// with `_` as `-`. `None` when the result breaks zerg's name rule.
#[must_use]
pub fn agent_name(app: &str, entity: &EntityId) -> Option<String> {
    let name: String = format!("{app}-{}", entity.as_str())
        .chars()
        .map(|c| match c {
            '_' => '-',
            c => c.to_ascii_lowercase(),
        })
        .collect();
    let ok = !name.is_empty()
        && name.len() <= MAX_AGENT_NAME
        && !name.starts_with('-')
        && name.bytes().all(is_agent_byte);
    ok.then_some(name)
}

/// The agent names of `entities` in `app`, and back.
///
/// # Errors
/// An entity has no valid name, or two entities share one.
pub fn agent_names(
    app: &str,
    entities: impl IntoIterator<Item = EntityId>,
) -> Result<BTreeMap<String, EntityId>, ZergError> {
    let mut names = BTreeMap::new();
    for e in entities {
        let name = agent_name(app, &e).ok_or_else(|| {
            ZergError::Config(format!("{e} has no zerg agent name in app {app:?}"))
        })?;
        if let Some(other) = names.insert(name.clone(), e.clone()) {
            return Err(ZergError::Config(format!(
                "{other} and {e} both map to the zerg agent {name}"
            )));
        }
    }
    Ok(names)
}

/// Where a hosted agent is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentState {
    /// Its Sprite comes up.
    Provisioning,
    /// lg answers.
    Ready,
    /// Its create failed, for this reason.
    Failed(String),
    /// A destroy waits for the owner.
    DestroyPending,
}

#[derive(Debug, Deserialize)]
struct StateBody {
    state: String,
    #[serde(default)]
    reason: Option<String>,
}

impl AgentState {
    fn of(body: &StateBody) -> Self {
        match body.state.as_str() {
            "ready" => Self::Ready,
            "provisioning" => Self::Provisioning,
            "destroy_pending" => Self::DestroyPending,
            other => Self::Failed(
                body.reason
                    .clone()
                    .unwrap_or_else(|| format!("state {other}")),
            ),
        }
    }
}

/// A failed call to zerg.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ZergError {
    /// The `[zerg]` config cannot work.
    #[error("zerg config: {0}")]
    Config(String),
    /// zerg did not answer, or the answer did not come in time.
    #[error("zerg unreachable: {0}")]
    Unreachable(String),
    /// zerg answered with an error status.
    #[error("zerg answered {status}: {body}")]
    Status {
        /// The HTTP status.
        status: u16,
        /// The body, cut short.
        body: String,
    },
    /// zerg's answer is not what the contract says.
    #[error("zerg answer: {0}")]
    Malformed(String),
}

/// The longest error body kept, in bytes.
const MAX_ERROR_BODY: usize = 300;

/// The client of one app.
#[derive(Debug, Clone)]
pub struct ZergClient {
    http: reqwest::Client,
    app: ZergApp,
}

impl ZergClient {
    /// A client of `app`.
    ///
    /// # Errors
    /// The HTTP client cannot be built.
    pub fn new(app: ZergApp) -> Result<Self, ZergError> {
        // reqwest comes with no TLS provider here. The first client
        // installs ring, as the MUD's other HTTP clients use; an
        // installed one stays.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let http = reqwest::Client::builder()
            .build()
            .map_err(|e| ZergError::Config(e.to_string()))?;
        Ok(Self { http, app })
    }

    /// The app this client is.
    #[must_use]
    pub const fn app(&self) -> &ZergApp {
        &self.app
    }

    fn url(&self, agent: &str, rest: &str) -> String {
        format!("{}{API}/{agent}{rest}", self.app.url.trim_end_matches('/'))
    }

    async fn send(
        &self,
        req: reqwest::RequestBuilder,
        timeout: Duration,
    ) -> Result<(u16, String), ZergError> {
        let res = req
            .bearer_auth(&self.app.token)
            .timeout(timeout)
            .send()
            .await
            .map_err(|e| ZergError::Unreachable(e.without_url().to_string()))?;
        let status = res.status().as_u16();
        let body = res
            .text()
            .await
            .map_err(|e| ZergError::Unreachable(e.without_url().to_string()))?;
        if (200..300).contains(&status) {
            Ok((status, body))
        } else {
            let mut cut = body;
            if cut.len() > MAX_ERROR_BODY {
                let mut at = MAX_ERROR_BODY;
                while !cut.is_char_boundary(at) {
                    at -= 1;
                }
                cut.truncate(at);
            }
            Err(ZergError::Status { status, body: cut })
        }
    }

    /// Creates `agent`, or updates its config, and returns its state.
    ///
    /// # Errors
    /// zerg is unreachable or refuses.
    pub async fn put_agent(&self, agent: &str, config_toml: &str) -> Result<AgentState, ZergError> {
        let req = self
            .http
            .put(self.url(agent, ""))
            .json(&json!({ "config_toml": config_toml }));
        let (status, body) = match self.send(req, API_TIMEOUT).await {
            // zerg answers a failed create 502 with its state body (Z15).
            Err(ZergError::Status { status: 502, body }) if state_of(&body).is_ok() => (502, body),
            other => other?,
        };
        if status == 202 && body.trim().is_empty() {
            return Ok(AgentState::Provisioning);
        }
        state_of(&body)
    }

    /// The state of `agent`.
    ///
    /// # Errors
    /// zerg is unreachable or refuses.
    pub async fn agent_state(&self, agent: &str) -> Result<AgentState, ZergError> {
        let (_, body) = self
            .send(self.http.get(self.url(agent, "")), API_TIMEOUT)
            .await?;
        state_of(&body)
    }

    /// Sends one lg owner request to `agent` and returns lg's answer.
    ///
    /// # Errors
    /// zerg is unreachable, refuses, or answers no JSON.
    pub async fn owner(
        &self,
        agent: &str,
        request: &Value,
        timeout: Duration,
    ) -> Result<Value, ZergError> {
        let req = self.http.post(self.url(agent, "/owner")).json(request);
        let (_, body) = self.send(req, timeout).await?;
        serde_json::from_str(&body).map_err(|e| ZergError::Malformed(e.to_string()))
    }

    /// Files a destroy of `agent`. It waits for the owner's approval in
    /// zerg; the MUD never destroys a Sprite. Returns the destroy's id, or
    /// `None` when the agent had no Sprite and zerg removed it at once.
    ///
    /// # Errors
    /// zerg is unreachable or refuses.
    pub async fn request_destroy(&self, agent: &str) -> Result<Option<String>, ZergError> {
        let (_, body) = self
            .send(self.http.delete(self.url(agent, "")), API_TIMEOUT)
            .await?;
        let v: Value =
            serde_json::from_str(&body).map_err(|e| ZergError::Malformed(e.to_string()))?;
        match &v["id"] {
            Value::String(id) => Ok(Some(id.clone())),
            Value::Number(n) => Ok(Some(n.to_string())),
            Value::Null if v["removed"] == true => Ok(None),
            _ => Err(ZergError::Malformed("a destroy answer with no id".into())),
        }
    }
}

fn state_of(body: &str) -> Result<AgentState, ZergError> {
    let b: StateBody =
        serde_json::from_str(body).map_err(|e| ZergError::Malformed(e.to_string()))?;
    Ok(AgentState::of(&b))
}

#[cfg(test)]
mod tests;
