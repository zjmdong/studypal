use async_trait::async_trait;
use serde_json::{json, Value};
use std::{collections::HashMap, path::Path, sync::Arc};
use studypal_harness::{
    registry::{module::*, tool::*},
    store::{Migration, Store},
};
#[allow(dead_code)]
#[path = "common/turn.rs"]
mod turn;

fn open_at(path: &Path, modules: Vec<Module>) -> anyhow::Result<ModuleRegistry> {
    ModuleRegistry::open_with(path, modules, &HashMap::new())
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
    // An existing 0.3 database already has the H-02 migrations.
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
fn duplicate_tool_names_both_modules() {
    let mut other = Module::new("other", "Other");
    other.tools.push(tool());
    fails(vec![base(), other], &["base", "other", "echo", "重复"]);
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
    let err = ModuleRegistry::open_with(&path, vec![child(), base()], &off)
        .err()
        .unwrap()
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
