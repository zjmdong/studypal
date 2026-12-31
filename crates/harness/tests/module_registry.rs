use async_trait::async_trait;
use serde_json::{json, Value};
use std::{collections::HashMap, path::Path, sync::Arc};
use studypal_harness::{
    registry::{module::*, tool::*},
    store::{Migration, Store, CORE_MIGRATIONS},
};
#[allow(dead_code)]
#[path = "common/turn.rs"]
mod turn;

fn open_at(path: &Path, modules: Vec<Module>) -> anyhow::Result<ModuleRegistry> {
    let overrides = HashMap::new();
    let mut migrations = CORE_MIGRATIONS.to_vec();
    migrations.extend(module_migrations(&modules, &overrides)?);
    let store = Store::open_with(path, &migrations)?;
    ModuleRegistry::with_store(store, modules, &overrides)
}

fn fails(modules: Vec<Module>, words: &[&str]) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.db");
    let err = open_at(&path, modules)
        .err()
        .expect("startup succeeded")
        .to_string();
    for word in words {
        assert!(err.contains(word), "{err} is missing {word}");
    }
}

struct Echo(ToolSpec);
#[async_trait]
impl Tool for Echo {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    async fn call(&self, _: &ToolContext, _: Value) -> ToolResult {
        ToolResult::ok("fixture")
    }
}
fn tool() -> Arc<dyn Tool> {
    Arc::new(Echo(ToolSpec::new(
        "echo",
        "fixture",
        json!({"type":"object"}),
        Permission::Read,
    )))
}

fn base() -> Module {
    let mut m = Module::new("base", "Base");
    m.migrations = &[Migration {
        id: "base/0001",
        sql: "CREATE TABLE base_items(id INTEGER PRIMARY KEY); INSERT INTO base_items VALUES(1);",
        logged: &[],
    }];
    m.tools.push(tool());
    m
}
fn child() -> Module {
    let mut m = Module::new("child", "Child");
    m.requires = &["base"];
    m.migrations = &[Migration {
        id: "child/0001",
        sql: "INSERT INTO base_items VALUES(2);",
        logged: &[],
    }];
    let mut cap = turn::capability();
    cap.tools = &["echo"];
    m.capabilities.push(cap);
    m
}

#[test]
fn startup_resolves_dependencies_and_runs_each_migration_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.db");
    // An existing 0.3 database already has the first migrations.
    drop(Store::open(&path).unwrap());
    for _ in 0..2 {
        let reg = open_at(&path, vec![child(), base()]).unwrap();
        assert_eq!(
            reg.modules().map(|m| m.id).collect::<Vec<_>>(),
            ["base", "child"]
        );
        assert_eq!(reg.capability("example").unwrap().tools, ["echo"]);
        assert!(reg.executor.contains("echo"));
        let count: i64 = reg
            .store
            .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM base_items", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(count, 2);
    }
}

#[test]
fn application_and_registry_share_one_store_per_startup() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("shared.db");
    let overrides = HashMap::from([("unused".into(), false)]);
    for _ in 0..2 {
        let mut first = base();
        first.migrations = &[Migration {
            id: "base/0001",
            sql: "INSERT INTO app_items VALUES (1);",
            logged: &[],
        }];
        let mut second = child();
        second.migrations = &[Migration {
            id: "child/0001",
            sql: "INSERT INTO app_items SELECT id + 1 FROM app_items;",
            logged: &[],
        }];
        let mut unused = Module::new("unused", "Unused");
        unused.migrations = &[Migration {
            id: "unused/0001",
            sql: "INSERT INTO app_items VALUES (3);",
            logged: &[],
        }];
        let modules = vec![second, unused, first];
        let planned = module_migrations(&modules, &overrides)?;
        assert_eq!(
            planned.iter().map(|m| m.id).collect::<Vec<_>>(),
            ["base/0001", "child/0001"]
        );
        let mut migrations = CORE_MIGRATIONS.to_vec();
        migrations.push(Migration {
            id: "app/0001",
            sql: "CREATE TABLE app_items(id INTEGER PRIMARY KEY);",
            logged: &[],
        });
        migrations.extend(planned);
        let store = Store::open_with(&path, &migrations)?;
        let writer = store.write_blocking(|_| Ok(std::thread::current().id()))?;
        let registry = ModuleRegistry::with_store(store.clone(), modules, &overrides)?;
        assert_eq!(
            registry
                .store
                .write_blocking(|_| Ok(std::thread::current().id()))?,
            writer
        );
        assert!(registry.context("unused").is_none());
        let ids = store.read(|c| {
            let mut stmt = c.prepare("SELECT id FROM app_items ORDER BY id")?;
            let ids = stmt
                .query_map([], |r| r.get::<_, i64>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(ids)
        })?;
        assert_eq!(ids, [1, 2]);
    }
    Ok(())
}

#[test]
fn duplicate_tool_names_both_modules() {
    let mut other = Module::new("other", "Other");
    other.tools.push(tool());
    fails(vec![base(), other], &["base", "other", "echo", "重复"]);
}

#[test]
fn capability_can_reference_a_turn_tool_without_registering_an_instance() {
    let dir = tempfile::tempdir().unwrap();
    let mut provider = base();
    provider.turn_tools = &["read_aloud"];
    let mut consumer = child();
    consumer.capabilities[0].tools = &["echo", "read_aloud"];
    let registry = open_at(&dir.path().join("test.db"), vec![consumer, provider]).unwrap();
    assert_eq!(
        registry.capability("example").unwrap().tools,
        ["echo", "read_aloud"]
    );
    assert_eq!(registry.executor.names().collect::<Vec<_>>(), ["echo"]);
}

#[test]
fn turn_tool_conflicts_with_registered_tool_in_either_order() {
    let provider = || {
        let mut m = Module::new("speech", "Speech");
        m.turn_tools = &["echo"];
        m
    };
    for modules in [vec![base(), provider()], vec![provider(), base()]] {
        fails(modules, &["base", "speech", "echo", "重复"]);
    }
    let mut m = base();
    m.turn_tools = &["echo"];
    fails(vec![m], &["base", "echo", "重复"]);
}

#[test]
fn two_modules_cannot_declare_the_same_turn_tool() {
    let mut a = Module::new("audio", "Audio");
    let mut b = Module::new("tutor", "Tutor");
    a.turn_tools = &["read_aloud"];
    b.turn_tools = &["read_aloud"];
    fails(vec![a, b], &["audio", "tutor", "read_aloud", "重复"]);
}

#[test]
fn disabled_module_cannot_supply_a_turn_tool_to_a_capability() {
    let mut provider = Module::new("speech", "Speech");
    provider.default_on = false;
    provider.turn_tools = &["read_aloud"];
    let mut consumer = child();
    consumer.capabilities[0].tools = &["read_aloud"];
    fails(
        vec![base(), consumer, provider],
        &["child", "example", "read_aloud", "不存在"],
    );
}

#[test]
fn turn_tool_names_follow_the_same_rules_as_registered_tools() {
    let mut m = Module::new("speech", "Speech");
    m.turn_tools = &["Read-Aloud"];
    fails(vec![m], &["speech", "Read-Aloud"]);
}

#[test]
fn missing_tool_names_module_and_capability() {
    let mut other = Module::new("other", "Other");
    let mut cap = turn::capability();
    cap.tools = &["absent_tool"];
    other.capabilities.push(cap);
    fails(vec![other], &["other", "example", "absent_tool"]);
}

#[test]
fn duplicate_capability_names_both_modules() {
    let mut a = Module::new("first", "First");
    let mut b = Module::new("second", "Second");
    a.capabilities.push(turn::capability());
    b.capabilities.push(turn::capability());
    fails(vec![a, b], &["first", "second", "example", "重复"]);
}

#[test]
fn missing_dependency_names_parent_and_dependency() {
    fails(vec![child()], &["child", "base", "缺少依赖"]);
}

#[test]
fn dependency_cycle_reports_the_path() {
    let mut a = base();
    a.requires = &["child"];
    fails(vec![a, child()], &["base -> child -> base"]);
}

#[test]
fn migration_prefix_must_match_the_whole_module_id() {
    let mut a = base();
    a.migrations = &[Migration {
        id: "base_extra/0001",
        sql: "SELECT 1;",
        logged: &[],
    }];
    fails(vec![a], &["base/", "base_extra/0001"]);
}

#[test]
fn disabled_module_registers_nothing_and_an_enabled_dependent_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.db");
    let mut m = base();
    m.default_on = false;
    m.capabilities.push(turn::capability());
    let reg = open_at(&path, vec![m]).unwrap();
    assert!(!reg.executor.contains("echo"));
    assert!(reg.capability("example").is_none() && reg.context("base").is_none());
    let count: i64 = reg
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT COUNT(*) FROM schema_migrations WHERE id='base/0001'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(count, 0);
    let off = HashMap::from([("base".into(), false)]);
    let err = module_migrations(&[child(), base()], &off)
        .unwrap_err()
        .to_string();
    assert!(err.contains("child") && err.contains("base") && err.contains("关闭"));
}

fn settings_module(id: &'static str) -> Module {
    let mut m = Module::new(id, "Preferences");
    m.settings.push(SettingSpec {
        key: "enabled",
        kind: SettingKind::Bool,
        default: json!(true),
    });
    m
}

#[tokio::test]
async fn declared_settings_are_typed_scoped_and_persistent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.db");
    let modules = || vec![settings_module("a"), settings_module("b")];
    let reg = open_at(&path, modules()).unwrap();
    let ctx = reg.context("a").unwrap();
    assert_eq!(ctx.read_setting("enabled").unwrap(), true);
    ctx.write_setting("enabled", json!(false)).await.unwrap();
    assert!(ctx
        .write_setting("enabled", json!("wrong type"))
        .await
        .is_err());
    assert!(ctx.write_setting("unknown", json!(1)).await.is_err());
    assert_eq!(
        reg.context("b").unwrap().read_setting("enabled").unwrap(),
        true
    );
    drop(reg);
    let reg = open_at(&path, modules()).unwrap();
    assert_eq!(
        reg.context("a").unwrap().read_setting("enabled").unwrap(),
        false
    );
}

#[test]
fn domain_events_reach_the_module_handler() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let dir = tempfile::tempdir().unwrap();
    let mut m = settings_module("handler");
    m.on_event = Some(|event, ctx| {
        assert_eq!(event.name, "fixture.updated");
        assert_eq!(event.payload, 1);
        assert_eq!(ctx.module_id(), "handler");
        assert_eq!(ctx.read_setting("enabled")?, true);
        CALLS.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    let reg = open_at(&dir.path().join("test.db"), vec![m]).unwrap();
    reg.dispatch(&DomainEvent {
        name: "fixture.updated",
        payload: json!(1),
    })
    .unwrap();
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
}

#[test]
fn conversation_end_runs_the_registered_job() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let dir = tempfile::tempdir().unwrap();
    let mut m = base();
    m.jobs.push(JobSpec {
        name: "finished",
        on_conversation_end: |conversation, ctx| {
            assert_eq!((conversation, ctx.module_id()), ("conversation-1", "base"));
            CALLS.fetch_add(1, Ordering::SeqCst);
            Ok(())
        },
    });
    let reg = open_at(&dir.path().join("test.db"), vec![m]).unwrap();
    reg.conversation_ended("conversation-1").unwrap();
    assert_eq!(CALLS.load(Ordering::SeqCst), 1);
}
