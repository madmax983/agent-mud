//! A mind whose `lg serve` zerg hosts (ADR 0023).
//!
//! It speaks lg's protocol as [`crate::littleguy::LittleguyMind`] does, so
//! the wake message, the persona and the card are the same. Only the link
//! changes: the config goes to zerg in a `PUT`, and each wake is a `chat`
//! through zerg's owner relay. The spend comes from each reply, as the
//! ledger stays on the Sprite.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use mud_world::EntityId;
use serde_json::json;
use tokio::sync::Mutex;

use super::{AgentState, ZergClient, ZergError};
use crate::littleguy::owner::LgLink;
use crate::littleguy::{LittleguyConfig, PersonaText, chat_answer, render_hosted};
use crate::mind::{
    BoxFuture, Mind, MindError, MindReply, MudTools, ToolNames, Usage, WakeContext, wake_message,
};

/// How long one wake's `chat` may take through zerg. The supervisor's
/// wake bound ends it sooner when it is lower.
pub const CHAT_TIMEOUT: Duration = Duration::from_secs(600);

/// What zerg last took for one agent.
#[derive(Debug, Clone)]
struct Sent {
    /// The config it took.
    config: String,
    /// Its state after that.
    state: AgentState,
    /// Counts the configs it took: the Steward's start key.
    generation: u32,
}

/// A mind that runs each entity as a zerg agent.
#[derive(Debug)]
pub struct ZergMind {
    client: Arc<ZergClient>,
    cfg: LittleguyConfig,
    personas: HashMap<EntityId, PersonaText>,
    agents: BTreeMap<EntityId, String>,
    sent: Mutex<HashMap<EntityId, Sent>>,
    quiet: std::sync::Mutex<BTreeSet<EntityId>>,
    revised: std::sync::Mutex<HashMap<EntityId, String>>,
}

impl ZergMind {
    /// A mind of `personas` on the app of `client`.
    ///
    /// # Errors
    /// An entity has no zerg agent name, or two share one.
    pub fn new(
        client: Arc<ZergClient>,
        cfg: LittleguyConfig,
        personas: HashMap<EntityId, PersonaText>,
    ) -> Result<Self, ZergError> {
        let names = super::agent_names(&client.app().app, personas.keys().cloned())?;
        let agents = names.into_iter().map(|(a, e)| (e, a)).collect();
        Ok(Self {
            client,
            cfg,
            personas,
            agents,
            sent: Mutex::new(HashMap::new()),
            quiet: std::sync::Mutex::new(BTreeSet::new()),
            revised: std::sync::Mutex::new(HashMap::new()),
        })
    }

    /// The zerg agent of `entity`.
    #[must_use]
    pub fn agent(&self, entity: &EntityId) -> Option<&str> {
        self.agents.get(entity).map(String::as_str)
    }

    /// The agent names this mind hosts, and their entities.
    #[must_use]
    pub fn agents(&self) -> BTreeMap<String, EntityId> {
        self.agents
            .iter()
            .map(|(e, a)| (a.clone(), e.clone()))
            .collect()
    }

    fn link(&self, entity: &EntityId) -> Option<LgLink> {
        Some(LgLink::Zerg {
            client: Arc::clone(&self.client),
            agent: self.agent(entity)?.to_owned(),
        })
    }

    /// The persona text of `entity`, with the Steward's revision.
    #[must_use]
    pub fn brief(&self, entity: &EntityId) -> Option<PersonaText> {
        let mut p = self.personas.get(entity)?.clone();
        if let Some(text) = self
            .revised
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(entity)
        {
            p.persona.clone_from(text);
        }
        Some(p)
    }

    /// Whether `entity`'s config is rendered quiet.
    #[must_use]
    pub fn is_quiet(&self, entity: &EntityId) -> bool {
        self.quiet
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(entity)
    }

    /// The config of `entity` as it should be now.
    fn config(&self, entity: &EntityId) -> Result<String, MindError> {
        let p = self
            .brief(entity)
            .ok_or_else(|| MindError::Unavailable(format!("no persona for {entity}")))?;
        Ok(render_hosted(&self.cfg, &p, self.is_quiet(entity)))
    }

    /// Makes zerg hold `entity`'s current config, and returns its link
    /// once lg answers there. A changed config goes in a `PUT`; an
    /// unchanged one only reads the state.
    ///
    /// # Errors
    /// [`MindError::Unavailable`] while zerg provisions the agent, when it
    /// failed or waits for a destroy, and when zerg is unreachable.
    pub async fn ensure(&self, entity: &EntityId) -> Result<LgLink, MindError> {
        let agent = self
            .agent(entity)
            .ok_or_else(|| MindError::Unavailable(format!("{entity} is not hosted on zerg")))?
            .to_owned();
        let config = self.config(entity)?;
        let mut sent = self.sent.lock().await;
        let state = match sent.get(entity) {
            Some(s) if s.config == config && s.state == AgentState::Ready => AgentState::Ready,
            Some(s) if s.config == config => self
                .client
                .agent_state(&agent)
                .await
                .map_err(MindError::from)?,
            prior => {
                let generation = prior.map_or(0, |s| s.generation.wrapping_add(1));
                let state = self
                    .client
                    .put_agent(&agent, &config)
                    .await
                    .map_err(MindError::from)?;
                sent.insert(
                    entity.clone(),
                    Sent {
                        config,
                        state: state.clone(),
                        generation,
                    },
                );
                state
            }
        };
        if let Some(s) = sent.get_mut(entity) {
            s.state = state.clone();
        }
        drop(sent);
        match state {
            AgentState::Ready => self
                .link(entity)
                .ok_or_else(|| MindError::Unavailable(format!("{entity} is not hosted on zerg"))),
            AgentState::Provisioning => Err(MindError::Unavailable(format!(
                "zerg is still bringing up {agent}"
            ))),
            AgentState::Failed(reason) => Err(MindError::Unavailable(format!(
                "zerg could not bring up {agent}: {reason}"
            ))),
            AgentState::DestroyPending => Err(MindError::Unavailable(format!(
                "{agent} waits for its owner to approve a destroy"
            ))),
        }
    }

    /// Sends the config again when zerg already holds one: the Steward
    /// then sends `reload`. An agent zerg never took gets it at its next
    /// wake.
    async fn resend(&self, entity: &EntityId) -> Result<(), MindError> {
        if self.sent.lock().await.contains_key(entity) {
            self.ensure(entity).await.map(|_| ())
        } else {
            Ok(())
        }
    }

    /// Renders `entity`'s config quiet or loud, and sends it.
    ///
    /// # Errors
    /// zerg does not take it.
    pub async fn set_quiet(&self, entity: &EntityId, quiet: bool) -> Result<(), MindError> {
        {
            let mut set = self
                .quiet
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if quiet {
                set.insert(entity.clone());
            } else {
                set.remove(entity);
            }
        }
        self.resend(entity).await
    }

    /// Sets the persona text the Steward revised (ADR 0019), and sends it.
    ///
    /// # Errors
    /// The entity is not this mind's, or zerg does not take it.
    pub async fn set_persona(&self, entity: &EntityId, text: String) -> Result<(), MindError> {
        if !self.personas.contains_key(entity) {
            return Err(MindError::Unavailable(format!("no persona for {entity}")));
        }
        self.revised
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(entity.clone(), text);
        self.resend(entity).await
    }

    /// Files a destroy of `entity`'s agent. It waits for the owner in zerg.
    /// `None` means the agent had no Sprite and zerg removed it at once.
    /// Either way the MUD wakes the agent no more.
    ///
    /// # Errors
    /// The entity is not hosted, or zerg refuses.
    pub async fn request_destroy(&self, entity: &EntityId) -> Result<Option<String>, MindError> {
        let agent = self
            .agent(entity)
            .ok_or_else(|| MindError::Unavailable(format!("{entity} is not hosted on zerg")))?;
        let id = self
            .client
            .request_destroy(agent)
            .await
            .map_err(MindError::from)?;
        if let Some(s) = self.sent.lock().await.get_mut(entity) {
            s.state = AgentState::DestroyPending;
        }
        Ok(id)
    }
}

/// A zerg failure as a wake sees it: the mind is not there now.
impl From<ZergError> for MindError {
    fn from(e: ZergError) -> Self {
        Self::Unavailable(e.to_string())
    }
}

impl crate::steward::OwnedDaemons for ZergMind {
    fn entities(&self) -> Vec<EntityId> {
        self.agents.keys().cloned().collect()
    }

    /// A hosted agent has no socket here.
    fn running_socket<'a>(&'a self, _: &'a EntityId) -> BoxFuture<'a, Option<PathBuf>> {
        Box::pin(std::future::ready(None))
    }

    /// The relay of an agent that zerg reported ready. It never creates
    /// one: only a wake does.
    fn running_link<'a>(&'a self, entity: &'a EntityId) -> BoxFuture<'a, Option<LgLink>> {
        Box::pin(async move {
            let ready = self
                .sent
                .lock()
                .await
                .get(entity)
                .is_some_and(|s| s.state == AgentState::Ready);
            if ready { self.link(entity) } else { None }
        })
    }

    fn start_key<'a>(&'a self, entity: &'a EntityId) -> BoxFuture<'a, Option<u32>> {
        Box::pin(async move { self.sent.lock().await.get(entity).map(|s| s.generation) })
    }

    fn brief(&self, entity: &EntityId) -> Option<PersonaText> {
        Self::brief(self, entity)
    }

    /// The ledger is on the Sprite: each reply carries its own spend.
    fn settle<'a>(&'a self, _: &'a EntityId, _: u64) -> BoxFuture<'a, Usage> {
        Box::pin(std::future::ready(Usage::default()))
    }

    fn set_quiet<'a>(
        &'a self,
        entity: &'a EntityId,
        quiet: bool,
    ) -> BoxFuture<'a, Result<(), MindError>> {
        Box::pin(Self::set_quiet(self, entity, quiet))
    }

    fn is_quiet(&self, entity: &EntityId) -> bool {
        Self::is_quiet(self, entity)
    }

    fn set_persona<'a>(
        &'a self,
        entity: &'a EntityId,
        text: String,
    ) -> BoxFuture<'a, Result<(), MindError>> {
        Box::pin(Self::set_persona(self, entity, text))
    }
}

impl Mind for ZergMind {
    fn kind(&self) -> &'static str {
        "zerg"
    }

    fn wake(
        &self,
        ctx: WakeContext,
        _tools: MudTools,
    ) -> BoxFuture<'_, Result<MindReply, MindError>> {
        Box::pin(async move {
            let LgLink::Zerg { client, agent } = self.ensure(&ctx.entity).await? else {
                return Err(MindError::Unavailable("not a zerg link".into()));
            };
            let request = json!({
                "kind": "chat",
                "message_id": ctx.wake_id,
                "text": wake_message(ToolNames::LITTLEGUY, &ctx),
            });
            let answer = client
                .owner(&agent, &request, CHAT_TIMEOUT)
                .await
                .map_err(MindError::from)?;
            chat_answer(answer)
        })
    }
}
