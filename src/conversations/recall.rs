//! Memory data is scoped and budgeted before joining the tutor's context.
mod quote;
mod undo;
use super::{compact::Plan, turn::Active, *};
use async_trait::async_trait;
use serde_json::json;
use studypal_harness::{
    agent::{
        compact::Receipt,
        context::{Entry, BOARD_TITLE},
        devlog::Recorder,
        events::Card,
    },
    channels::scene::Scene,
    embedding::{Embedder, Input, Vector},
    llm::tokens::TokenEstimator,
    modules::memory::{
        retrieval::{self, Hit, Query},
        write::{
            enabled, key, quoted_text, without_request, Accounting, Change, Decision, Fact,
            Remembered, Writer,
        },
    },
    registry::tool::{Permission, Tool, ToolContext, ToolError, ToolReceipt, ToolResult, ToolSpec},
};

pub(crate) fn describe_memory(system: &mut String, dropped: usize) {
    system.push_str(if dropped == 0 {
        "\n资料说明：记忆块是当前项目和全局的完整有效记忆。"
    } else {
        "\n资料说明：记忆块超限，较早的条目可能未列出。"
    });
    // Keep this prefix independent of the current date and question. A list
    // may span multiple weekdays and its row count isn't a fact's quantity.
    system.push_str(concat!(
        "问个人安排、目标或习惯时直接据此答。学习片段是旧对话，里面的判断和确认要求不能推翻记忆。\n",
        "先按题目限定的对象、类别、地点、时间逐条查全记忆块，条件同时满足才选。名称、数量与单位取自对应原文。只答所问。\n",
        "多条默认同时有效。不同对象、同一活动的不同日程都可并存，列全匹配项，不说冲突或让学生二选一。",
        "记录较新不代表替换。只有明确改动或同一对象的同一属性确实互斥时才取新值。",
        "原文表明同一活动现在换了时间或已经取消，排除旧安排。明确新增则保留原安排。改期答活动名和新时间，省略的活动名可从前文补全。“此前记为”只供追溯，旧值不算现行。\n",
        "问某活动在哪几天、什么时段，找全这项活动的记录，逐条照录〔星期·时段〕中的时间词，保留原文的附加条件。",
        "同一天有多个时段，就在该星期下逐一列出。每周某天只指这一天，不能扩成每天，也不能自行改写时段。\n",
        "问某天有哪些安排，别漏每天的活动和未限定星期的固定时段。没有清单也要核对原文，每天的活动只改了时段仍然每天适用，按新时段答。\n",
        "本机日期只用于需要日期的提问。只问时段未指定哪天时，按整周列出该时段各项及对应星期，不能限定为今天。",
        "只问某天某时段，就只答该时段。无安排或有空时一句话答完就停，不概括全天，不列别的时段。",
        "\n有“按记忆推算”清单时，以标题为时间范围。问该范围的全部安排，按这份列表列全，每个编号只算一次，不重复加上记忆块中的同一项。",
        "只问某件事就只答匹配项。清单总数是编号项数，天数按不同日期算，具体数量按原文答。",
        "另列的未识别记录不在总数内，逐条按原文判断，补充仍适用的活动，已取消或已改走的不算。"
    ));
}

#[cfg(test)]
tokio::task_local! {
    pub(crate) static TEST_NOW: i64;
}

fn turn_time() -> i64 {
    #[cfg(test)]
    if let Ok(now) = TEST_NOW.try_with(|t| *t) {
        return now;
    }
    now_ms()
}

pub(crate) const EPISODE_LIMIT: usize = 3;
pub(crate) const EPISODE_BUDGET: u64 = 1536;

fn project(c: &Connection, id: &str) -> DbResult<String> {
    Ok(c.query_row(
        "SELECT project_id FROM conversations WHERE client_id=? AND deleted=0",
        [id],
        |r| r.get(0),
    )?)
}

fn lookup(active: &Active, text: &str, args: &Value, budget: u64) -> DbResult<Vec<Hit>> {
    if !active.store.read(|c| Ok(enabled(c)?))? {
        return Ok(vec![]);
    }
    let vector = crate::embedding::current().and_then(|m| m.encode(Input::Query, text).ok());
    let date = |k: &str| {
        args[k].as_i64().or_else(|| {
            retrieval::midnight(
                chrono::NaiveDate::parse_from_str(args[k].as_str()?, "%Y-%m-%d").ok()?,
            )
        })
    };
    active.store.read(|c| {
        if !enabled(c)? {
            return Ok(vec![]);
        }
        let project = project(c, &active.chat)?;
        let q = Query {
            text,
            vector: vector.as_ref(),
            project: &project,
            only_project: args["project"].as_str(),
            local_context: false,
            kind: args["type"].as_str(),
            since: date("since"),
            until: date("until"),
            now: now_ms(),
            limit: args["limit"].as_u64().unwrap_or(8).clamp(1, 50) as usize,
            offset: args["offset"].as_u64().unwrap_or_default() as usize,
            budget,
        };
        let index = active.vectors.read().unwrap_or_else(|p| p.into_inner());
        Ok(retrieval::search_tool(c, &index, &q)?)
    })
}

impl Active {
    pub async fn mark_used(&self, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        let _ = self
            .store
            .write(move |tx| {
                if enabled(tx)? {
                    retrieval::used(tx, &ids, now_ms())?;
                }
                Ok(())
            })
            .await;
    }

    pub async fn recall(&self, plan: &mut Plan, question: &str, scene: &Scene) -> Option<String> {
        // One local date per turn, even if recall is disabled or spans midnight.
        let now = turn_time();
        plan.extras.today = retrieval::calendar_line(now);
        let limit = plan.limit;
        let recent: Vec<_> = plan
            .history
            .iter()
            .rev()
            .take(2)
            .map(|t| t.question.as_str())
            .collect();
        let scene = scene
            .attachments
            .iter()
            .map(|a| a.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let query = retrieval::compose(question, &scene, &recent);
        let current = question.to_owned();
        let active = self.clone();
        let result = tokio::task::spawn_blocking(move || -> DbResult<_> {
            if !active.store.read(|c| Ok(enabled(c)?))? {
                return Err(invalid());
            }
            // Reuse the episode query when possible. Only overflow needs an
            // extra embedding for a question with history or attachments.
            let model = crate::embedding::current();
            let encode = |s: &str| model.and_then(|m| m.encode(Input::Query, s).ok());
            let vector = encode(&query);
            let board_vector = vector.as_ref().filter(|_| query.trim() == current.trim());
            active.store.read(|c| {
                if !enabled(c)? {
                    return Err(invalid());
                }
                let id = project(c, &active.chat)?;
                let instructions: String =
                    c.query_row("SELECT instructions FROM projects WHERE id=?", [&id], |r| {
                        r.get(0)
                    })?;
                let index = active.vectors.read().unwrap_or_else(|p| p.into_inner());
                let q = Query {
                    text: &current,
                    vector: board_vector,
                    project: &id,
                    now,
                    budget: (limit * 8 / 100)
                        .saturating_sub(TokenEstimator::default().text(BOARD_TITLE)),
                    local_context: true,
                    ..Default::default()
                };
                let board = retrieval::board_with_encoder(c, &index, &q, encode)?;
                let hits = retrieval::episodes(
                    c,
                    &index,
                    &Query {
                        text: &query,
                        vector: vector.as_ref(),
                        limit: EPISODE_LIMIT,
                        budget: EPISODE_BUDGET.min(limit / 100),
                        ..q
                    },
                )
                .unwrap_or_else(|_| {
                    crate::diag!("memory", "学习片段检索失败，已保留看板");
                    Vec::new()
                });
                let episodes = hits
                    .into_iter()
                    .map(|h| Entry {
                        text: h.context_line(),
                        id: h.id,
                    })
                    .collect();
                Ok((instructions, board, episodes))
            })
        })
        .await;
        let (instructions, board, episodes) = result.ok()?.ok()?;
        if board.overflow {
            crate::diag!("memory", "记忆块超限，舍弃 {} 条", board.dropped);
        }
        plan.extras.board_dropped = board.overflow.then_some(board.dropped);
        // Do not infer availability from the absence of an agenda. A narrow
        // question still has a scope even when only the original notes match.
        plan.extras.turn_hint = (board.single_period && !board.entries.is_empty()).then_some(concat!(
            "本轮日程范围提示：若只问该时段的安排或是否有空，只用一句话答所问时段。",
            "有安排就列出活动名，无安排就说该时段未记录安排。答完即止，不追加其他日期、全天概况或频率推断。\n"
        ));
        plan.extras.board = board.entries;
        plan.extras.agenda = board.agenda;
        plan.extras.episodes = episodes;
        Some(instructions)
    }
}

// Only a standalone imperative with a quotable body. Mentions,
// questions and negated requests keep normal model choice. Tool-side
// validation of intent, quote and the memory switch is still mandatory.
pub fn direct_request(question: &str, wake_words: &[String]) -> bool {
    let text = quote::without_address(question.trim(), wake_words);
    let body = without_request(text);
    let prefix = &text[..text.len() - body.len()];
    (prefix.ends_with(['：', ':', '，', ',', ' '])
        || matches!(
            prefix,
            "请记住" | "请记下" | "帮我记住" | "帮我记下" | "请帮我记住" | "请帮我记下"
        ))
        && !key(body).is_empty()
        && body.chars().count() <= 120
        && !body.contains('\n')
        && !quote::mixed(body)
        && ![
            "不要记",
            "别记",
            "不用记",
            "无需记",
            "忘掉",
            "删除",
            "don't remember",
            "do not remember",
        ]
        .iter()
        .any(|s| body.to_ascii_lowercase().contains(s))
}

/// A save followed by something else: “请记住我喜欢图解。另外 5 的平方是多少？”.
pub fn starts_with_request(question: &str, wake_words: &[String]) -> bool {
    let end = question
        .find(['。', '！', '；', ';', '!', '\n'])
        .or_else(|| question.find(". "));
    let first = &question[..end.unwrap_or(question.len())];
    direct_request(first, wake_words)
}

#[test]
fn a_save_before_a_question_is_recognised() {
    let wake = ["小派".to_owned()];
    assert!(starts_with_request(
        "小派，请记住我喜欢用图解。另外 5 的平方是多少？",
        &wake
    ));
    assert!(starts_with_request("请记住：下次先给提示。", &[]));
    for q in [
        "记住：上次怎么说的？",
        "5 的平方是多少？请记住我喜欢图解。",
        "请记住：不要记下这个。再讲一遍",
    ] {
        assert!(!starts_with_request(q, &[]));
    }
}

#[test]
fn only_direct_save_commands_request_a_first_tool() {
    assert!(direct_request("请记住：下次先给提示。", &[]));
    assert!(direct_request("Remember, I study on Sundays.", &[]));
    assert!(direct_request("请记住我的化学目标是95分", &[]));
    for q in [
        "请记住：",
        "还记住吗？",
        "请记住：不要记下这个",
        "请记住：这条不用记住",
        "请记住：这条无需记下",
        "记住：上次怎么说的？",
        "我写了一句请记住：目标",
    ] {
        assert!(!direct_request(q, &[]));
    }
}

#[derive(Clone)]
pub struct Comparison<'a> {
    pub provider: &'a dyn studypal_harness::llm::Provider,
    pub model: &'a str,
    pub notify: crate::tutor_turn::Notify,
    pub flash: bool,
    pub recorder: Option<&'a Recorder>,
}
struct Charge<'a> {
    active: &'a Active,
    turn: &'a str,
    comparison: &'a Comparison<'a>,
}
#[async_trait]
impl Accounting for Charge<'_> {
    async fn record(&self, receipt: Receipt) {
        let m = self.comparison;
        stats::charge(self.active, "memory", m.flash, receipt, &m.notify).await;
        if let Some(rec) = m.recorder {
            rec.background_usage(self.turn, "memory", receipt.usage);
        }
    }
}

struct MemoryTool<'a> {
    active: Active,
    question: String,
    wake_words: &'a [String],
    spec: ToolSpec,
    comparison: Option<Comparison<'a>>,
}

enum MemoryEdit {
    Existing {
        text: String,
        exact: bool,
        first_citation: bool,
    },
    Created {
        revision: i64,
        text: String,
        retired: Option<(String, String)>,
    },
    Forgotten {
        revision: i64,
        prior: String,
    },
}

#[cfg(test)]
pub fn tools(active: &Active, question: &str) -> Vec<Arc<dyn Tool>> {
    for_turn(active, question, &[], None)
}

pub fn for_turn<'a>(
    active: &Active,
    question: &str,
    wake_words: &'a [String],
    comparison: Option<Comparison<'a>>,
) -> Vec<Arc<dyn Tool + 'a>> {
    let mut list = vec![];
    for (name, description, parameters, permission) in [
        (
            "search_memory",
            "查学习片段（type=episode）、更早的历史版本（type=history），或遗忘前获取记忆编号。问当前安排、目标、习惯直接用记忆块。时间可用毫秒或 YYYY-MM-DD，until 不含当天。",
            json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string"},
                    "type": {"type": "string"},
                    "project": {"type": "string"},
                    "since": {"type": ["integer", "string"]},
                    "until": {"type": ["integer", "string"]},
                    "offset": {"type": "integer", "minimum": 0},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 50}
                },
                "required": ["query"],
                "additionalProperties": false
            }),
            Permission::Read,
        ),
        (
            "remember",
            "学生明确要求记住时必须先调用。text 只逐字摘录本轮要求保存的事实，不超过120字，不改写。不含称呼、唤醒词、请求语、问句或其他请求。若摘录夹带问题，请只摘录事实重试，再解答问题。按结果如实转述新增、更新或之前已记着，不能将已有说成刚保存。失败时说明没有保存。",
            json!({
                "type": "object",
                "properties": {
                    "text": {"type": "string", "minLength": 1, "maxLength": 120}
                },
                "required": ["text"],
                "additionalProperties": false
            }),
            Permission::Write,
        ),
        (
            "forget",
            "仅在学生明确要求遗忘时，按记忆编号移除一条事实。",
            json!({
                "type": "object",
                "properties": {
                    "id": {"type": "string"}
                },
                "required": ["id"],
                "additionalProperties": false
            }),
            Permission::Write,
        ),
    ] {
        let mut spec = ToolSpec::new(name, description, parameters, permission);
        spec.undo = permission == Permission::Write;
        list.push(Arc::new(MemoryTool {
            active: active.clone(),
            question: question.into(),
            wake_words,
            spec,
            comparison: comparison.clone(),
        }) as Arc<dyn Tool + 'a>);
    }
    list
}

// E5 uses different prefixes for the query and for a stored passage.
// A failed embedding may still leave us a usable vector for the other role.
#[derive(Default)]
struct FactVectors {
    query: Option<Vector>,
    passage: Option<(String, Vector)>,
}

fn fact_vectors(model: &dyn Embedder, text: &str) -> FactVectors {
    FactVectors {
        query: model.encode(Input::Query, text).ok(),
        passage: model
            .encode(Input::Passage, text)
            .ok()
            .map(|v| (model.version().to_owned(), v)),
    }
}

impl MemoryTool<'_> {
    async fn decide(&self, ctx: &ToolContext, text: &str, query: Option<&Vector>) -> Decision {
        let Some(m) = &self.comparison else {
            return Decision::Add;
        };
        let Ok(project) = self.active.store.read(|c| project(c, &self.active.chat)) else {
            crate::diag!("memory", "comparison skipped after project lookup failed");
            return Decision::Add;
        };
        let charge = Charge {
            active: &self.active,
            turn: &ctx.turn_id,
            comparison: m,
        };
        let writer = Writer {
            provider: m.provider,
            accounting: Some(&charge),
            model: m.model,
            store: &self.active.store,
            project: &project,
            index: &self.active.vectors,
            encoder: None,
            cancel: &ctx.cancel,
        };
        writer.decide(text, &self.question, query).await
    }

    async fn run(&self, ctx: &ToolContext, args: Value) -> anyhow::Result<ToolResult> {
        let active = self.active.clone();
        let op = self.spec.name;
        if op == "search_memory" {
            let hits = tokio::task::spawn_blocking(move || {
                lookup(
                    &active,
                    args["query"].as_str().unwrap_or_default(),
                    &args,
                    4000,
                )
            })
            .await??;
            self.active
                .mark_used(hits.iter().map(|h| h.id.clone()).collect())
                .await;
            return Ok(ToolResult::ok(
                hits.iter()
                    .map(|h| h.line(now_ms()))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ));
        }
        let question = key(&self.question);
        let save = op == "remember";
        let requested = if save {
            ["记住", "记下", "记一下", "remember"]
                .iter()
                .any(|w| question.contains(&key(w)))
        } else {
            ["忘记", "忘掉", "删除", "不要记", "forget"]
                .iter()
                .any(|w| question.contains(&key(w)))
        };
        let negated = [
            "不用记",
            "无需记",
            "不要记住",
            "别记住",
            "别记下",
            "不要记下",
            "别记一下",
            "不要记一下",
            "不要忘",
            "别忘",
            "不要删除",
            "don't forget",
            "do not forget",
            "don't remember",
            "do not remember",
        ]
        .iter()
        .any(|w| question.contains(&key(w)));
        anyhow::ensure!(requested && !negated, "no explicit request");
        let excerpt = args["text"].as_str().unwrap_or_default().trim();
        let text = if save {
            let Some(original) = quoted_text(&self.question, excerpt)
                .filter(|s| excerpt.chars().count() <= 120 && s.chars().count() <= 120)
            else {
                return Ok(ToolResult::error(ToolError::InvalidArgs(
                    "摘录与原话不符。请重新调用 remember，逐字复制学生要求保存的连续原文，保留原来的用词和语序，不要概括，不含其他请求，最多120字。".into(),
                )));
            };
            original
        } else {
            excerpt
        };
        // Verify the complete quote above, including any ASR spelling.
        let text = without_request(quote::without_address(text, self.wake_words));
        if save && quote::mixed(text) {
            return Ok(ToolResult::error(ToolError::InvalidArgs(
                "摘录里有问句或其他请求。请只逐字摘录要保存的事实，重新调用 remember，再回答学生的问题。".into(),
            )));
        }
        let text = text.to_owned();
        let original = self.question.trim();
        let command = quote::without_address(original, self.wake_words);
        let prefix_len = (command != original)
            .then(|| key(&original[..original.len() - without_request(command).len()]).len());
        let utterance = self.question.clone();
        anyhow::ensure!(!save || !key(&text).is_empty(), "empty fact");
        let now = now_ms();
        let FactVectors { query, passage } = if save {
            tokio::task::spawn_blocking({
                let text = text.clone();
                let store = self.active.store.clone();
                move || {
                    if !store.read(|c| Ok(enabled(c)?)).unwrap_or(false) {
                        return FactVectors::default();
                    }
                    crate::embedding::current()
                        .map(|m| fact_vectors(m, &text))
                        .unwrap_or_default()
                }
            })
            .await?
        } else {
            FactVectors::default()
        };
        let unit = passage.as_ref().map(|(_, e)| *e);
        let decision = if save {
            self.decide(ctx, &text, query.as_ref()).await
        } else {
            Decision::Add
        };
        let cancel = ctx.cancel.clone();
        let complete = save && quote::covers_request(command, &text);
        let (id, edit) =
            self.active
                .store
                .write(move |tx| {
                    if cancel.is_cancelled() || !enabled(tx)? {
                        return Err(invalid());
                    }
                    let project = project(tx, &active.chat)?;
                    if save {
                        if tx.query_row(
                            "SELECT EXISTS(SELECT 1 FROM settings_kv WHERE key='memory.after'
                            AND CAST(value_json AS INTEGER)>=?)",
                            [now],
                            |r| r.get::<_, bool>(0),
                        )? {
                            return Err(invalid());
                        }
                        let chat: String = tx.query_row(
                            "SELECT id FROM conversations WHERE client_id=?",
                            [&active.chat],
                            |r| r.get(0),
                        )?;
                        tx.execute(
                            "INSERT INTO turns(
                             id,conversation_id,seq,started_at,capability,client_id
                         )
                         SELECT ?1,?2,coalesce(max(seq),0)+1,?3,'tutor',?4
                         FROM turns WHERE conversation_id=?2
                         ON CONFLICT(conversation_id,client_id) DO NOTHING",
                            params![new_id(), chat, now, active.anchor],
                        )?;
                        let source = tx.query_row(
                            "SELECT id FROM turns WHERE conversation_id=? AND client_id=?",
                            params![chat, active.anchor],
                            |r| r.get(0),
                        )?;
                        let fact = Fact {
                            quote: utterance,
                            text,
                            kind: "note".into(),
                            tags: vec![],
                            sources: vec![source],
                        };
                        let mut change = Change {
                            fact,
                            op: "ADD".into(),
                            target: None,
                            scope: format!("project:{project}"),
                            embedding: passage,
                        };
                        let (item, first_citation) = change
                            .remember_with_citation(tx, decision, prefix_len)?
                            .ok_or_else(invalid)?;
                        let id = match item {
                            Remembered::Created(id) => id,
                            Remembered::Existing(id) => {
                                // Exact matches and verified merges both cite an existing
                                // row. Read the actual wording under the same write lock.
                                let text = tx.query_row(
                                    "SELECT text FROM memory_items WHERE id=?",
                                    [&id],
                                    |r| r.get(0),
                                )?;
                                return Ok((
                                    id,
                                    MemoryEdit::Existing {
                                        text,
                                        exact: change.target.is_none(),
                                        first_citation,
                                    },
                                ));
                            }
                        };
                        // Read the exact stored wording alongside the undo revision.
                        // A generated acknowledgement can change a number even when
                        // the quote and the write were both correct.
                        let (revision, text) = tx.query_row(
                            "SELECT updated_at,text FROM memory_items WHERE id=?",
                            [&id],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )?;
                        // Only a committed supersede has a revalidated predecessor.
                        Ok((
                            id,
                            MemoryEdit::Created {
                                revision,
                                text,
                                retired: change.target,
                            },
                        ))
                    } else {
                        let id = args["id"].as_str().ok_or_else(invalid)?;
                        let prior: String = tx.query_row(
                            "SELECT status FROM memory_items
                         WHERE id=? AND status IN ('active','pinned')",
                            [id],
                            |r| r.get(0),
                        )?;
                        let revision = tx.query_row(
                        "UPDATE memory_items SET status='deleted',updated_at=max(updated_at+1,?)
                         WHERE id=? RETURNING updated_at",
                        params![now, id], |r| r.get::<_, i64>(0),
                    )?;
                        tx.execute("DELETE FROM memory_fts WHERE ref_id=?", [id])?;
                        Ok((id.into(), MemoryEdit::Forgotten { revision, prior }))
                    }
                })
                .await?;
        let chinese = studypal_harness::channels::scene::asks_in_chinese(original);
        let (before, revision, retired, caption) = match edit {
            MemoryEdit::Existing {
                text,
                exact,
                first_citation,
            } => {
                // Cite only the unchanged row. Even a mistaken semantic match must
                // not confirm the student's new wording or permit deleting the row.
                let repeated = exact && !first_citation;
                let mut result = ToolResult::ok(if repeated {
                    format!("本轮已确认该记录，请勿重复确认，只回答剩余问题。编号：{id}")
                } else if exact {
                    format!("这条之前已经记着了，没有重复保存。编号：{id}")
                } else {
                    format!("仅关联了原记录，已向学生显示原文。未另存新内容，请勿再确认，只回答剩余问题。编号：{id}")
                });
                result.card = Some(Card {
                    kind: "memory".into(),
                    data: json!({"id":id,"action":op,"existing":true}),
                });
                if repeated {
                    return Ok(result);
                }
                let text = if chinese {
                    format!("保留的原记录是「{text}」。没有另存新内容。")
                } else {
                    format!("The existing memory is “{text}”. No new entry was added.")
                };
                result.receipt = Some(ToolReceipt { text, complete });
                return Ok(result);
            }
            MemoryEdit::Created {
                revision,
                text,
                retired,
            } => {
                let caption = match (&retired, chinese) {
                    (Some((_, old)), true) => format!("已将「{old}」更新为「{text}」。"),
                    (Some((_, old)), false) => format!("Updated “{old}” to “{text}”."),
                    (None, true) => format!("已保存「{text}」。"),
                    (None, false) => format!("Saved “{text}”."),
                };
                (String::new(), revision, retired, Some(caption))
            }
            MemoryEdit::Forgotten { prior, revision } => (prior, revision, None, None),
        };
        {
            let mut index = self
                .active
                .vectors
                .write()
                .unwrap_or_else(|p| p.into_inner());
            if let Some((old, ..)) = &retired {
                index.upsert(old.clone(), None);
            }
            index.upsert(id.clone(), unit);
        }
        let token = json!([id, before, revision]).to_string();
        let receipt = if retired.is_some() {
            "已更新，已向学生显示新旧原文，请勿重复说明更新"
        } else if save {
            "已新增，未替换其他记忆。已向学生显示原文，请勿重复确认，只回答剩余问题"
        } else {
            "已遗忘"
        };
        let mut result = ToolResult::ok(format!("{receipt}：{id}"));
        result.card = Some(Card {
            kind: "memory".into(),
            data: json!({"id":id,"action":op,"undo_token":token}),
        });
        result.undo_token = Some(token);
        // A shorter extract can leave another question or request to answer.
        result.receipt = caption.map(|text| ToolReceipt { text, complete });
        Ok(result)
    }
}

#[async_trait]
impl Tool for MemoryTool<'_> {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }
    async fn call(&self, ctx: &ToolContext, args: Value) -> ToolResult {
        self.run(ctx, args).await.unwrap_or_else(|_| {
            ToolResult::error(ToolError::Denied(
                "无法执行，请检查记忆编号、开关和本轮的明确要求。".into(),
            ))
        })
    }
    async fn undo(&self, _: &ToolContext, token: &str) -> anyhow::Result<()> {
        undo::restore(&self.active, token).await
    }
}

#[test]
fn remember_uses_separate_query_and_passage_embeddings() {
    struct Encoder;
    impl Embedder for Encoder {
        fn version(&self) -> &str {
            "fake"
        }

        fn encode(&self, kind: Input, _: &str) -> anyhow::Result<Vector> {
            let mut v = [0.; studypal_harness::embedding::DIM];
            v[match kind {
                Input::Query => 0,
                Input::Passage => 1,
            }] = 1.;
            Ok(v)
        }
    }
    let vectors = fact_vectors(&Encoder, "fact");
    assert_eq!(vectors.query.unwrap()[0], 1.);
    let (version, passage) = vectors.passage.unwrap();
    assert_eq!(version, "fake");
    assert_eq!(passage[1], 1.);
}
