//! Builds the mind of every agent entity from the config and the cast.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Context as _;
use autumn_harvest_agent::AgentModel;
use autumn_harvest_agent::openai::OpenAiModel;
use autumn_plugin_agent::{LlmClient, OpenAiCompatibleClient};
use mud_mcp::TokenRegistry;
use mud_script::{MindRuntime, ScriptHost};
use mud_supervisor::ambient::AmbientMind;
use mud_supervisor::harvest::{HarvestMind, HarvestPersona};
use mud_supervisor::littleguy::{LittleguyConfig, LittleguyMind, Persona, PersonaText};
use mud_supervisor::mind::Mind;
use mud_supervisor::scripted::ScriptedMind;
use mud_supervisor::steward::OwnedDaemons;
use mud_supervisor::zerg::ZergClient;
use mud_supervisor::zerg::mind::ZergMind;
use mud_world::pack::{CastDef, Tier};
use mud_world::{EntityId, Game, Seq, WorldPack};

use crate::config::{Env, ModelConfig, MudConfig, Runtime};

/// The minds of a world, and the littleguy daemons to stop at exit.
#[derive(Debug)]
pub struct Minds {
    /// One mind per agent entity.
    pub by_entity: HashMap<EntityId, Arc<dyn Mind>>,
    /// The littleguy minds, one per model alias.
    pub littleguy: Vec<Arc<LittleguyMind>>,
    /// The minds zerg hosts, one per model alias (ADR 0023).
    pub zerg: Vec<Arc<ZergMind>>,
}

impl Minds {
    /// Every lg daemon the Steward watches: the local ones, then the
    /// ones zerg hosts.
    #[must_use]
    pub fn daemons(&self) -> Vec<Arc<dyn OwnedDaemons>> {
        self.littleguy
            .iter()
            .map(|m| Arc::clone(m) as Arc<dyn OwnedDaemons>)
            .chain(
                self.zerg
                    .iter()
                    .map(|m| Arc::clone(m) as Arc<dyn OwnedDaemons>),
            )
            .collect()
    }
}

const fn runtime_for(cfg: &MudConfig, tier: Tier) -> Option<Runtime> {
    match tier {
        Tier::Persistent => Some(cfg.minds.persistent),
        Tier::Turing => Some(cfg.minds.turing),
        Tier::Ambient => Some(cfg.minds.ambient),
        Tier::None | Tier::Mob => None,
    }
}

fn model_alias(c: &CastDef) -> String {
    c.mind.model.clone().unwrap_or_else(|| "default".into())
}

fn model<'a>(cfg: &'a MudConfig, alias: &str) -> anyhow::Result<&'a ModelConfig> {
    cfg.models
        .get(alias)
        .or_else(|| cfg.models.get("default"))
        .with_context(|| format!("no [models.{alias}] (or [models.default]) in the config"))
}

/// The lg config of model `alias`, local or hosted.
fn lg_config(cfg: &MudConfig, alias: &str) -> LittleguyConfig {
    let lg = &cfg.littleguy;
    LittleguyConfig {
        bin: lg.bin.clone(),
        data_dir: lg.data_dir.clone(),
        mcp_url: cfg.server.mcp_url(),
        provider: lg.provider.clone(),
        model_name: lg
            .model_names
            .get(alias)
            .or_else(|| lg.model_names.get("default"))
            .cloned(),
        base_url: lg.base_url.clone(),
        max_steps: lg.max_steps,
        heartbeat_minutes: lg.heartbeat_minutes,
        research: lg.research,
        notes: lg.notes,
        compaction: lg.compaction(),
        max_request_bytes: lg.max_request_bytes,
        window: lg.window,
        refine: lg.refine,
        ..LittleguyConfig::default()
    }
}

fn littleguy_mind(
    cfg: &MudConfig,
    pack: &WorldPack,
    alias: &str,
    members: &[(&EntityId, &CastDef)],
    body: &str,
    tokens: &TokenRegistry,
    cursor: &dyn Fn(&EntityId) -> Seq,
) -> anyhow::Result<LittleguyMind> {
    let config = lg_config(cfg, alias);
    let mut personas = HashMap::new();
    for (id, c) in members {
        let token = tokens
            .issue_at((*id).clone(), cursor(id))
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        personas.insert(
            (*id).clone(),
            Persona {
                name: c.name.clone(),
                persona: pack.persona_prompt(id),
                goal: c.goal.clone(),
                body: body.to_owned(),
                token,
            },
        );
    }
    Ok(LittleguyMind::new(config, personas))
}

/// A mind zerg hosts for `members` (ADR 0023). Each member gets an MCP
/// token at its cursor, as a local one does. zerg's gateway forwards the
/// agent's name, and `forwarded` maps that name to the token.
#[expect(
    clippy::too_many_arguments,
    reason = "the same inputs as littleguy_mind, plus the shared client and the map"
)]
fn zerg_mind(
    cfg: &MudConfig,
    pack: &WorldPack,
    alias: &str,
    members: &[(&EntityId, &CastDef)],
    body: &str,
    tokens: &TokenRegistry,
    cursor: &dyn Fn(&EntityId) -> Seq,
    client: &Arc<ZergClient>,
    forwarded: &mut HashMap<String, String>,
) -> anyhow::Result<ZergMind> {
    let mut personas = HashMap::new();
    for (id, c) in members {
        personas.insert(
            (*id).clone(),
            PersonaText {
                name: c.name.clone(),
                persona: pack.persona_prompt(id),
                goal: c.goal.clone(),
                body: body.to_owned(),
            },
        );
    }
    let mind = ZergMind::new(Arc::clone(client), lg_config(cfg, alias), personas)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    for (agent, id) in mind.agents() {
        let token = tokens
            .issue_at(id.clone(), cursor(&id))
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        forwarded.insert(agent, token);
    }
    Ok(mind)
}

/// The runtime of `id`: zerg when `[zerg] entities` names it.
fn hosted_runtime(cfg: &MudConfig, id: &EntityId, rt: Runtime) -> Runtime {
    if cfg.zerg.entities.iter().any(|e| e == id.as_str()) {
        Runtime::Zerg
    } else {
        rt
    }
}

/// Checks that every entity `[zerg] entities` names is an agent of the
/// cast that may live on zerg.
fn check_hosted(cfg: &MudConfig, pack: &WorldPack) -> anyhow::Result<()> {
    for e in &cfg.zerg.entities {
        let id = EntityId::from(e.as_str());
        let c = pack
            .cast
            .get(&id)
            .with_context(|| format!("[zerg] entities names {e}, who is not in the cast"))?;
        anyhow::ensure!(
            matches!(c.mind.tier, Tier::Persistent | Tier::Turing),
            "[zerg] entities names {e}, a {:?} entity; zerg hosts persistent and turing minds",
            c.mind.tier
        );
    }
    Ok(())
}

/// The world's scripts, for the minds: the host and the game it reads.
#[derive(Debug, Clone, Copy)]
pub struct MindScripts<'a> {
    /// The scripts.
    pub host: &'a Arc<ScriptHost>,
    /// The world.
    pub game: &'a Arc<Game>,
}

/// The runtime of an entity: its tier's, unless its mind binding asks for
/// `runtime = "rhai"` and the config allows it.
fn effective_runtime(
    cfg: &MudConfig,
    id: &EntityId,
    tier_runtime: Runtime,
    scripts: Option<MindScripts<'_>>,
) -> Runtime {
    let Some(s) = scripts else {
        return tier_runtime;
    };
    if s.host.mind_runtime(id) == Some(MindRuntime::Rhai) {
        if cfg.scripts.allow_runtime_override {
            return Runtime::Scripted;
        }
        tracing::warn!(
            "{id}: runtime = \"rhai\" ignored ([scripts] allow_runtime_override = false)"
        );
    } else if s.host.has_mind(id) && tier_runtime != Runtime::Scripted {
        tracing::info!("{id}: runs on {tier_runtime:?}; its rhai mind script is unused");
    }
    tier_runtime
}

/// The harvest persona of cast member `c`. Only a Persistent or Turing
/// entity books its own wakes (ADR 0008): an ambient one gets neither the
/// wake tools nor the wake habit.
fn harvest_persona(pack: &WorldPack, id: &EntityId, c: &CastDef, body: &str) -> HarvestPersona {
    HarvestPersona {
        name: c.name.clone(),
        persona: pack.persona_prompt(id),
        goal: c.goal.clone(),
        body: body.to_owned(),
        wakes: matches!(c.mind.tier, Tier::Persistent | Tier::Turing),
    }
}

/// The harvest mind of model `alias` for `members`.
fn harvest_mind(
    cfg: &MudConfig,
    pack: &WorldPack,
    alias: &str,
    members: &[(&EntityId, &CastDef)],
    body: &str,
) -> anyhow::Result<Arc<dyn Mind>> {
    let m = model(cfg, alias)?;
    let client: Arc<dyn AgentModel> = Arc::new(
        OpenAiModel::with_key_from(&m.base_url, m.model.clone(), &m.key_env)
            .map_err(|e| anyhow::anyhow!("model {alias}: {e}"))?,
    );
    let personas = members
        .iter()
        .map(|(id, c)| ((*id).clone(), harvest_persona(pack, id, c, body)))
        .collect();
    Ok(Arc::new(
        HarvestMind::new(client, Some(cfg.littleguy.data_dir.clone()), personas)
            .with_history(cfg.minds.harvest.history()?),
    ))
}

/// The plugin-agent mind of model `alias` for ambient `members`.
fn ambient_mind(
    cfg: &MudConfig,
    pack: &WorldPack,
    alias: &str,
    members: &[(&EntityId, &CastDef)],
    body: &str,
) -> anyhow::Result<Arc<dyn Mind>> {
    let m = model(cfg, alias)?;
    let key = std::env::var(&m.key_env)
        .with_context(|| format!("{} is not set (model {alias})", m.key_env))?;
    let client: Arc<dyn LlmClient> = Arc::new(
        OpenAiCompatibleClient::new(m.base_url.clone(), m.model.clone(), key)
            .map_err(|e| anyhow::anyhow!("model {alias}: {e}"))?,
    );
    let cards = members
        .iter()
        .map(|(id, c)| {
            (
                (*id).clone(),
                (
                    c.name.clone(),
                    pack.persona_prompt(id),
                    c.goal.clone(),
                    body.to_owned(),
                ),
            )
        })
        .collect();
    Ok(Arc::new(AmbientMind::new(client, cards)))
}

/// Builds every mind.
///
/// Littleguy entities get a fresh MCP token each, whose `mud_events`
/// cursor starts at `cursor(entity)`: after a restart, the entity's replay
/// floor (ADR 0011, [`mud_supervisor::replay::boot_floor`]). With
/// scripts, the scripted mind runs Rhai mind scripts too, and an entity
/// whose binding asks for `runtime = "rhai"` runs on it whatever its tier.
///
/// # Errors
/// A model alias is missing, a key variable is unset, or a client fails.
pub fn build(
    cfg: &MudConfig,
    pack: &WorldPack,
    tokens: &TokenRegistry,
    cursor: &dyn Fn(&EntityId) -> Seq,
    scripts: Option<MindScripts<'_>>,
) -> anyhow::Result<Minds> {
    build_in(
        cfg,
        pack,
        tokens,
        cursor,
        scripts,
        &crate::config::process_env,
    )
}

/// [`build`], with zerg's secrets read from `env`.
///
/// # Errors
/// As [`build`], and `[zerg]` cannot work: no URL or app, or a token
/// variable is unset.
pub fn build_in(
    cfg: &MudConfig,
    pack: &WorldPack,
    tokens: &TokenRegistry,
    cursor: &dyn Fn(&EntityId) -> Seq,
    scripts: Option<MindScripts<'_>>,
    env: Env<'_>,
) -> anyhow::Result<Minds> {
    let mut mind = ScriptedMind::from_cast(&pack.cast);
    if let Some(s) = scripts {
        mind = mind.with_scripts(Arc::clone(s.host), Arc::clone(s.game), cfg.world.seed);
    }
    let scripted: Arc<dyn Mind> = Arc::new(mind);
    let mut by_entity: HashMap<EntityId, Arc<dyn Mind>> = HashMap::new();
    let mut groups: HashMap<(Runtime, String), Vec<(&EntityId, &CastDef)>> = HashMap::new();
    check_hosted(cfg, pack)?;
    for (id, c) in &pack.cast {
        let Some(rt) = runtime_for(cfg, c.mind.tier) else {
            continue;
        };
        let rt = hosted_runtime(cfg, id, effective_runtime(cfg, id, rt, scripts));
        match rt {
            Runtime::Scripted => {
                by_entity.insert(id.clone(), Arc::clone(&scripted));
            }
            Runtime::Zerg if c.mind.tier == Tier::Ambient => {
                anyhow::bail!("{id}: zerg hosts persistent and turing minds, not ambient ones");
            }
            Runtime::PluginAgent if c.mind.tier != Tier::Ambient => {
                anyhow::bail!(
                    "{id}: plugin-agent is for ambient NPCs; pick harvest or littleguy for {:?}",
                    c.mind.tier
                );
            }
            _ => groups
                .entry((rt, model_alias(c)))
                .or_default()
                .push((id, c)),
        }
    }
    // Every agent's prompt states the pack's own rule for a body, the one
    // `help` gives, never a rate of its own.
    let body = pack.body_rules();
    let mut littleguy = Vec::new();
    let mut zerg = Vec::new();
    let mut forwarded = HashMap::new();
    let client = if groups.keys().any(|(rt, _)| *rt == Runtime::Zerg) {
        Some(Arc::new(
            ZergClient::new(cfg.zerg.app_in(env)?).map_err(|e| anyhow::anyhow!("{e}"))?,
        ))
    } else {
        None
    };
    for ((rt, alias), members) in groups {
        let mind: Arc<dyn Mind> = match rt {
            Runtime::Harvest => harvest_mind(cfg, pack, &alias, &members, &body)?,
            Runtime::PluginAgent => ambient_mind(cfg, pack, &alias, &members, &body)?,
            Runtime::Littleguy => {
                let m = Arc::new(littleguy_mind(
                    cfg, pack, &alias, &members, &body, tokens, cursor,
                )?);
                littleguy.push(Arc::clone(&m));
                m
            }
            Runtime::Zerg => {
                let client = client.as_ref().context("a zerg mind with no zerg client")?;
                let m = Arc::new(zerg_mind(
                    cfg,
                    pack,
                    &alias,
                    &members,
                    &body,
                    tokens,
                    cursor,
                    client,
                    &mut forwarded,
                )?);
                zerg.push(Arc::clone(&m));
                m
            }
            Runtime::Scripted => continue,
        };
        for (id, _) in members {
            by_entity.insert(id.clone(), Arc::clone(&mind));
        }
    }
    if !littleguy.is_empty() {
        for w in cfg.littleguy.warnings(&cfg.models) {
            tracing::warn!("{w}");
        }
    }
    if !forwarded.is_empty() {
        tokens.forward(cfg.zerg.upstream_token_in(env)?, forwarded);
    }
    Ok(Minds {
        by_entity,
        littleguy,
        zerg,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scripts_of(pack: &Arc<WorldPack>) -> (Arc<ScriptHost>, Arc<Game>) {
        let host = Arc::new(ScriptHost::bundled_crypt_v01(pack).unwrap());
        let game = Game::new(
            mud_world::World::new(Arc::clone(pack), 1),
            None,
            Arc::new(mud_world::ManualClock::new(0)),
        );
        (host, game)
    }

    #[test]
    fn minds_build_honours_runtime_rhai() {
        let pack = Arc::new(WorldPack::crypt_v01().unwrap());
        let (host, game) = scripts_of(&pack);
        let mut cfg = MudConfig::default();
        cfg.minds.ambient = Runtime::PluginAgent;
        // No model key is needed: Hale, the only ambient NPC, runs on Rhai.
        cfg.models.clear();
        let s = MindScripts {
            host: &host,
            game: &game,
        };
        let m = build(&cfg, &pack, &TokenRegistry::new(), &|_| Seq(0), Some(s)).unwrap();
        assert_eq!(m.by_entity[&EntityId::from("guard_01")].kind(), "scripted");
        assert!(
            build(&cfg, &pack, &TokenRegistry::new(), &|_| Seq(0), None).is_err(),
            "without scripts Hale needs a model"
        );
    }

    #[test]
    fn runtime_override_can_be_refused_by_config() {
        let pack = Arc::new(WorldPack::crypt_v01().unwrap());
        let (host, game) = scripts_of(&pack);
        let mut cfg = MudConfig::default();
        cfg.minds.ambient = Runtime::PluginAgent;
        cfg.scripts.allow_runtime_override = false;
        let s = MindScripts {
            host: &host,
            game: &game,
        };
        let id = EntityId::from("guard_01");
        assert_eq!(
            effective_runtime(&cfg, &id, Runtime::PluginAgent, Some(s)),
            Runtime::PluginAgent
        );
        cfg.scripts.allow_runtime_override = true;
        assert_eq!(
            effective_runtime(&cfg, &id, Runtime::PluginAgent, Some(s)),
            Runtime::Scripted
        );
        let torin = EntityId::from("torin");
        assert_eq!(
            effective_runtime(&cfg, &torin, Runtime::Littleguy, Some(s)),
            Runtime::Littleguy
        );
    }

    #[test]
    fn defaults_script_every_agent_and_issue_no_tokens() {
        let pack = WorldPack::crypt_v01().unwrap();
        let tokens = TokenRegistry::new();
        let m = build(&MudConfig::default(), &pack, &tokens, &|_| Seq(0), None).unwrap();
        let mut ids: Vec<&str> = m.by_entity.keys().map(EntityId::as_str).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["guard_01", "marta", "pc_kestrel", "torin", "vich"]);
        assert!(m.by_entity.values().all(|m| m.kind() == "scripted"));
        assert!(tokens.is_empty());
    }

    #[test]
    fn littleguy_entities_get_one_token_each() {
        let pack = WorldPack::crypt_v01().unwrap();
        let tokens = TokenRegistry::new();
        let mut cfg = MudConfig::default();
        cfg.minds.persistent = Runtime::Littleguy;
        let torin = EntityId::from("torin");
        let cursor = |e: &EntityId| if *e == torin { Seq(9) } else { Seq(2) };
        let m = build(&cfg, &pack, &tokens, &cursor, None).unwrap();
        assert_eq!(tokens.len(), 3, "marta, torin, vich");
        assert_eq!(tokens.cursors_of(&torin), [Seq(9)], "issued at its floor");
        assert_eq!(tokens.cursors_of(&EntityId::from("marta")), [Seq(2)]);
        assert_eq!(m.by_entity[&EntityId::from("torin")].kind(), "littleguy");
        assert_eq!(
            m.by_entity[&EntityId::from("pc_kestrel")].kind(),
            "scripted"
        );
        assert_eq!(m.littleguy.len(), 1);
    }

    #[tokio::test]
    async fn every_agent_prompt_states_the_packs_own_body_rule() {
        // A pack whose recovery step is 5 minutes, with no come-to roll:
        // the prompt an lg serve gets says so, as `help` does.
        let mut pack = WorldPack::crypt_v01().unwrap();
        pack.recovery = mud_world::pack::RecoveryRules {
            come_to_roll: None,
            every_secs: 300,
        };
        let dir = tempfile::tempdir().unwrap();
        let tokens = TokenRegistry::new();
        let mut cfg = MudConfig::default();
        cfg.minds.persistent = Runtime::Littleguy;
        cfg.littleguy.bin = dir.path().join("no-such-lg");
        cfg.littleguy.data_dir = dir.path().join("agents");
        // The autonomy keys pass through to each daemon's config.
        cfg.littleguy.window = 12;
        cfg.littleguy.research = false;
        cfg.littleguy.compaction = false;
        cfg.littleguy.heartbeat_minutes = 15;
        cfg.littleguy.notes = false;
        cfg.littleguy.max_request_bytes = 123_456;
        let m = build(&cfg, &pack, &tokens, &|_| Seq(0), None).unwrap();
        let marta = EntityId::from("marta");
        assert!(m.littleguy[0].ensure(&marta).await.is_err(), "no binary");
        let text =
            std::fs::read_to_string(m.littleguy[0].entity_dir(&marta).join("lg.toml")).unwrap();
        let v: toml::Table = toml::from_str(&text).unwrap();
        assert_eq!(v["window"].as_integer(), Some(12));
        assert_eq!(v["heartbeat"]["research"].as_bool(), Some(false));
        assert_eq!(v["heartbeat"]["every_minutes"].as_integer(), Some(15));
        assert!(!v.contains_key("compaction"));
        assert_eq!(v["tools"]["files"].as_bool(), Some(false), "notes off");
        assert_eq!(v["max_request_bytes"].as_integer(), Some(123_456));
        let system = v["system"].as_str().unwrap();
        assert!(!system.contains("write_note"), "no note tool: {system}");
        assert!(system.contains(&pack.body_rules()), "{system}");
        // The card reaches the daemon's prompt whole (ADR 0018).
        assert!(system.contains(&pack.persona_prompt(&marta)), "{system}");
        assert!(system.contains("What you remember:"), "{system}");
        assert!(system.contains("every 5 minutes"), "{system}");
        assert!(!system.contains("every minute"), "{system}");
        assert!(!system.contains("roll"), "{system}");
    }

    #[test]
    fn only_agents_that_book_get_the_wake_tools_on_harvest() {
        let pack = WorldPack::crypt_v01().unwrap();
        let hp = |id: &str| {
            let id = EntityId::from(id);
            harvest_persona(&pack, &id, &pack.cast[&id], "b")
        };
        let wakes = |id: &str| hp(id).wakes;
        assert!(
            hp("torin").persona.contains("What you remember:"),
            "the card"
        );
        assert!(!wakes("guard_01"), "ambient");
        assert!(wakes("torin"), "persistent");
        assert!(wakes("pc_kestrel"), "turing");
        assert_eq!(hp("torin").body, "b");
    }

    #[test]
    fn a_missing_model_alias_is_reported() {
        let pack = WorldPack::crypt_v01().unwrap();
        let mut cfg = MudConfig::default();
        cfg.minds.persistent = Runtime::Harvest;
        let e = build(&cfg, &pack, &TokenRegistry::new(), &|_| Seq(0), None).unwrap_err();
        assert!(e.to_string().contains("[models.flash]"), "{e}");
        cfg.minds.persistent = Runtime::PluginAgent;
        assert!(build(&cfg, &pack, &TokenRegistry::new(), &|_| Seq(0), None).is_err());
    }
}
