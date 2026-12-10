//! Module startup and the hooks available to active modules.
use super::{capability::CapabilityManifest, executor::Executor, tool::Tool};
use crate::store::{Migration, Store, CORE_MIGRATIONS};
use anyhow::{bail, ensure, Context, Result};
use rusqlite::{params, OptionalExtension};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

pub struct Module {
    pub id: &'static str,
    pub name: &'static str,
    pub default_on: bool,
    pub requires: &'static [&'static str],
    pub migrations: &'static [Migration],
    pub tools: Vec<Arc<dyn Tool>>,
    pub capabilities: Vec<CapabilityManifest>,
    pub settings: Vec<SettingSpec>,
    pub on_event: Option<fn(&DomainEvent, &ModuleContext<'_>) -> Result<()>>,
    pub jobs: Vec<JobSpec>,
}

impl Module {
    pub fn new(id: &'static str, name: &'static str) -> Self {
        Self {
            id,
            name,
            default_on: true,
            requires: &[],
            migrations: &[],
            tools: vec![],
            capabilities: vec![],
            settings: vec![],
            on_event: None,
            jobs: vec![],
        }
    }
}

/// Namespaced notifications between modules, independent of the streamed turn events.
pub struct DomainEvent {
    pub name: &'static str,
    pub payload: Value,
}

/// The only job trigger in 0.3.0.
pub struct JobSpec {
    pub name: &'static str,
    pub on_conversation_end: fn(&str, &ModuleContext<'_>) -> Result<()>,
}

pub struct SettingSpec {
    pub key: &'static str,
    pub kind: SettingKind,
    pub default: Value,
}

#[derive(Clone, Copy, Debug)]
pub enum SettingKind {
    Bool,
    Integer,
    Number,
    Text,
}

impl SettingKind {
    fn accepts(self, value: &Value) -> bool {
        match self {
            Self::Bool => value.is_boolean(),
            Self::Integer => value.is_i64() || value.is_u64(),
            Self::Number => value.is_number(),
            Self::Text => value.is_string(),
        }
    }
}

pub struct ModuleContext<'a> {
    module: &'a Module,
    store: &'a Store,
}

impl ModuleContext<'_> {
    pub fn module_id(&self) -> &'static str {
        self.module.id
    }

    fn setting(&self, key: &str) -> Result<(&SettingSpec, String)> {
        let id = self.module.id;
        let spec = self
            .module
            .settings
            .iter()
            .find(|s| s.key == key)
            .with_context(|| format!("模块 {id} 未登记设置 {key}"))?;
        Ok((spec, format!("module/{id}/{key}")))
    }

    /// Blocking read; an unset preference uses its declared default.
    pub fn read_setting(&self, key: &str) -> Result<Value> {
        let (spec, path) = self.setting(key)?;
        let stored: Option<String> = self.store.read(|conn| {
            Ok(conn
                .query_row(
                    "SELECT value_json FROM settings_kv WHERE key = ?1",
                    [&path],
                    |row| row.get(0),
                )
                .optional()?)
        })?;
        let Some(raw) = stored else {
            return Ok(spec.default.clone());
        };
        let value =
            serde_json::from_str(&raw).with_context(|| format!("设置 {path} 不是有效 JSON"))?;
        ensure!(spec.kind.accepts(&value), "设置 {path} 类型不符");
        Ok(value)
    }

    pub async fn write_setting(&self, key: &str, value: Value) -> Result<()> {
        let (spec, path) = self.setting(key)?;
        ensure!(spec.kind.accepts(&value), "设置 {path} 类型不符");
        let json = serde_json::to_string(&value)?;
        self.store
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO settings_kv(key, value_json) VALUES (?1, ?2)
                ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
                    params![path, json],
                )?;
                Ok(())
            })
            .await?;
        Ok(())
    }
}

pub struct ModuleRegistry {
    active: Vec<Module>,
    pub executor: Executor,
    pub store: Store,
}

impl ModuleRegistry {
    /// Synchronous startup, before accepting turns. Overrides take precedence over default_on.
    pub fn open(path: impl AsRef<Path>, overrides: &HashMap<String, bool>) -> Result<Self> {
        Self::open_with(path, crate::modules::all(), overrides)
    }

    pub fn open_with(
        path: impl AsRef<Path>,
        modules: Vec<Module>,
        overrides: &HashMap<String, bool>,
    ) -> Result<Self> {
        let active = active_modules(modules, overrides)?;
        let migrations = collect_migrations(&active)?;
        let store = Store::open_with(path, &migrations)?;
        let executor = register(&active)?;
        Ok(Self {
            active,
            executor,
            store,
        })
    }

    pub fn modules(&self) -> impl Iterator<Item = &Module> {
        self.active.iter()
    }

    pub fn capabilities(&self) -> impl Iterator<Item = &CapabilityManifest> {
        self.active.iter().flat_map(|m| &m.capabilities)
    }

    pub fn capability(&self, id: &str) -> Option<&CapabilityManifest> {
        self.capabilities().find(|cap| cap.id == id)
    }

    pub fn context(&self, id: &str) -> Option<ModuleContext<'_>> {
        self.active
            .iter()
            .find(|m| m.id == id)
            .map(|module| ModuleContext {
                module,
                store: &self.store,
            })
    }

    pub fn dispatch(&self, event: &DomainEvent) -> Result<()> {
        for module in &self.active {
            if let Some(handler) = module.on_event {
                handler(
                    event,
                    &ModuleContext {
                        module,
                        store: &self.store,
                    },
                )
                .with_context(|| format!("模块 {} 处理事件 {} 失败", module.id, event.name))?;
            }
        }
        Ok(())
    }

    pub fn conversation_ended(&self, id: &str) -> Result<()> {
        for module in &self.active {
            let ctx = ModuleContext {
                module,
                store: &self.store,
            };
            for job in &module.jobs {
                (job.on_conversation_end)(id, &ctx)
                    .with_context(|| format!("模块 {} 任务 {} 失败", module.id, job.name))?;
            }
        }
        Ok(())
    }
}

fn active_modules(modules: Vec<Module>, overrides: &HashMap<String, bool>) -> Result<Vec<Module>> {
    let mut pending = HashMap::new();
    let mut ids = Vec::new();
    for module in modules {
        let id = module.id;
        ensure!(!id.is_empty() && !id.contains('/'), "模块 id {id:?} 无效");
        ensure!(pending.insert(id, module).is_none(), "模块 {id} 重复注册");
        ids.push(id);
    }
    let mut visiting = Vec::new();
    let mut active = Vec::new();
    let mut enabled = HashMap::new();
    for id in ids {
        visit(
            id,
            &mut pending,
            overrides,
            &mut visiting,
            &mut enabled,
            &mut active,
        )?;
    }
    Ok(active)
}

fn visit(
    id: &'static str,
    pending: &mut HashMap<&str, Module>,
    overrides: &HashMap<String, bool>,
    visiting: &mut Vec<&'static str>,
    enabled: &mut HashMap<&'static str, bool>,
    active: &mut Vec<Module>,
) -> Result<bool> {
    if let Some(&on) = enabled.get(id) {
        return Ok(on);
    }
    if let Some(i) = visiting.iter().position(|&parent| parent == id) {
        bail!("模块依赖成环：{} -> {id}", visiting[i..].join(" -> "));
    }
    let module = pending
        .remove(id)
        .with_context(|| format!("模块 {} 缺少依赖 {id}", visiting.last().unwrap_or(&id)))?;
    let on = overrides.get(id).copied().unwrap_or(module.default_on);
    visiting.push(id);
    for dep in module.requires {
        let dep_on = visit(dep, pending, overrides, visiting, enabled, active)?;
        ensure!(!on || dep_on, "模块 {id} 依赖的模块 {dep} 已关闭");
    }
    visiting.pop();
    enabled.insert(id, on);
    if on {
        active.push(module);
    }
    Ok(on)
}

fn collect_migrations(modules: &[Module]) -> Result<Vec<Migration>> {
    let mut migrations = CORE_MIGRATIONS.to_vec();
    let mut ids: HashSet<_> = migrations.iter().map(|m| m.id).collect();
    for module in modules {
        for m in module.migrations {
            ensure!(
                m.id.split_once('/')
                    .is_some_and(|(owner, name)| owner == module.id && !name.is_empty()),
                "模块 {} 的迁移 {} 必须使用 {}/ 前缀",
                module.id,
                m.id,
                module.id
            );
            ensure!(ids.insert(m.id), "模块 {} 的迁移 {} 重复", module.id, m.id);
            migrations.push(*m);
        }
    }
    Ok(migrations)
}

fn register(modules: &[Module]) -> Result<Executor> {
    let mut executor = Executor::new();
    let mut tools = HashMap::new();
    let mut capabilities = HashMap::new();
    for m in modules {
        for tool in &m.tools {
            let name = tool.spec().name;
            if let Some(owner) = tools.insert(name, m.id) {
                bail!("模块 {} 和 {owner} 重复注册工具 {name}", m.id);
            }
            executor
                .register(tool.clone())
                .with_context(|| format!("模块 {} 注册工具 {name} 失败", m.id))?;
        }
        for cap in &m.capabilities {
            if let Some(owner) = capabilities.insert(cap.id, m.id) {
                bail!("模块 {} 和 {owner} 重复注册能力 {}", m.id, cap.id);
            }
        }
        let mut keys = HashSet::new();
        for spec in &m.settings {
            ensure!(
                keys.insert(spec.key),
                "模块 {} 重复注册设置 {}",
                m.id,
                spec.key
            );
            ensure!(
                spec.kind.accepts(&spec.default),
                "模块 {} 设置 {} 的默认值类型不符",
                m.id,
                spec.key
            );
        }
    }
    for m in modules {
        for cap in &m.capabilities {
            for name in cap.tools {
                ensure!(
                    executor.contains(name),
                    "模块 {} 的能力 {} 引用了不存在的工具 {name}",
                    m.id,
                    cap.id
                );
            }
        }
    }
    Ok(executor)
}
