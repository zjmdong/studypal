//! Projects are archived reversibly. Never cascade-delete students' conversations.
use super::*;
use serde_json::json;

pub(super) fn available(c: &Connection, id: &str) -> DbResult<()> {
    c.query_row(
        "SELECT 1 FROM projects WHERE id=? AND archived=0",
        [id],
        |_| Ok(()),
    )
    .map_err(Into::into)
}

fn name(s: &str) -> DbResult<&str> {
    let s = s.trim();
    if s.is_empty() || s.chars().any(char::is_control) || s.chars().count() > 120 {
        return Err(invalid());
    }
    Ok(s)
}

fn list(c: &Connection) -> DbResult<Vec<Value>> {
    let mut q = c.prepare(
        "SELECT p.id,p.name,p.archived,p.id=json_extract(k.value_json,'$'),
        (SELECT count(*) FROM conversations c WHERE c.project_id=p.id AND c.deleted=0)
        FROM projects p JOIN settings_kv k ON k.key='desktop.default_project'
        ORDER BY p.archived,4 DESC,p.created_at,p.id",
    )?;
    let rows=q.query_map([],|r|Ok(json!({"id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,
        "archived":r.get::<_,bool>(2)?,"is_default":r.get::<_,bool>(3)?,"count":r.get::<_,i64>(4)?})))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

enum Edit {
    Create(String),
    Rename(String, String),
    Archive(String, bool),
    Move(String, String),
}
impl Edit {
    fn apply(self, tx: &Transaction<'_>) -> DbResult<String> {
        let now = now_ms();
        let (n, id) = match self {
            Self::Create(text) => {
                let id = new_id();
                (
                    tx.execute(
                        "INSERT INTO projects(id,name,created_at,updated_at) VALUES(?1,?2,?3,?3)",
                        params![id, name(&text)?, now],
                    )?,
                    id,
                )
            }
            Self::Rename(id, text) => (
                tx.execute(
                    "UPDATE projects SET name=?,updated_at=? WHERE id=?",
                    params![name(&text)?, now, id],
                )?,
                id,
            ),
            Self::Archive(id, archived) => {
                if archived && id == default_project(tx)? {
                    return Err(invalid());
                }
                (
                    tx.execute(
                        "UPDATE projects SET archived=?,updated_at=? WHERE id=?",
                        params![archived, now, id],
                    )?,
                    id,
                )
            }
            Self::Move(chat, id) => {
                available(tx, &id)?;
                (
                    tx.execute(
                        "UPDATE conversations SET project_id=? WHERE client_id=? AND deleted=0",
                        params![id, chat],
                    )?,
                    id,
                )
            }
        };
        if n != 1 {
            return Err(invalid());
        }
        Ok(id)
    }
    async fn run(self, db: &Database) -> Cmd<String> {
        db.db()
            .await?
            .store
            .write(move |tx| self.apply(tx))
            .await
            .map_err(|_| "项目操作失败，请检查名称和项目状态。".into())
    }
}

#[tauri::command]
pub async fn projects_list(db: State<'_, Database>) -> Cmd<Vec<Value>> {
    db.db().await?.read(list).await
}
#[tauri::command]
pub async fn project_create(db: State<'_, Database>, name: String) -> Cmd<String> {
    Edit::Create(name).run(&db).await
}
#[tauri::command]
pub async fn project_rename(db: State<'_, Database>, id: String, name: String) -> Cmd<()> {
    Edit::Rename(id, name).run(&db).await.map(drop)
}
#[tauri::command]
pub async fn project_archive(db: State<'_, Database>, id: String, archived: bool) -> Cmd<()> {
    Edit::Archive(id, archived).run(&db).await.map(drop)
}
#[tauri::command(rename_all = "snake_case")]
pub async fn conversation_move(db: State<'_, Database>, id: String, project_id: String) -> Cmd<()> {
    Edit::Move(id, project_id).run(&db).await.map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn projects_keep_ownership_across_live_updates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_owned();
        let db = tokio::task::spawn_blocking(move || HistoryDb::open(&path))
            .await
            .unwrap()
            .unwrap();
        let (default, course) = db
            .store
            .write(|tx| {
                let default = default_project(tx)?;
                assert!(Edit::Archive(default.clone(), true).apply(tx).is_err());
                assert!(Edit::Create(" ".into()).apply(tx).is_err());
                let course = Edit::Create(" 代数 ".into()).apply(tx)?;
                Edit::Rename(course.clone(), "数论".into()).apply(tx)?;
                assert_eq!(list(tx)?[1]["name"], "数论");
                Ok((default, course))
            })
            .await
            .unwrap();
        let save = |live| {
            serde_json::from_value::<Save>(
                json!({"id":"c","project_id":if live{None}else{Some(&course)},"live":live,
            "updated":123,"create":!live,"title":"lesson","changes":[]}),
            )
            .unwrap()
        };
        db.save(save(false)).await.unwrap();
        db.save(save(true)).await.unwrap();
        db.store
            .write(move |tx| {
                assert_eq!(list(tx)?[1]["count"], 1);
                assert_eq!(
                    tx.query_row(
                        "SELECT kind FROM conversations WHERE project_id=?",
                        [&course],
                        |r| r.get::<_, String>(0)
                    )?,
                    "live"
                );
                Edit::Archive(course.clone(), true).apply(tx)?;
                Edit::Move("c".into(), default).apply(tx)?;
                assert!(Edit::Move("c".into(), course.clone()).apply(tx).is_err());
                Edit::Archive(course.clone(), false).apply(tx)?;
                Edit::Move("c".into(), course).apply(tx)?;
                assert_eq!(list(tx)?[1]["count"], 1);
                Ok(())
            })
            .await
            .unwrap();
    }
}
