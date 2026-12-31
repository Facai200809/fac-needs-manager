//! questionnaire_writer：worker 出卷幂等/多卷并行/摘要聚合（ADR-010 独立生命周期）
//! （FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::worker::questionnaire

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, Set};
use serde_json::json;

use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::questionnaire_item::{
    ActiveModel as ItemActive, Column as ItemColumn, Entity as ItemEntity, ItemStatus,
};
use crate::shared::models::questionnaire_round::{
    ActiveModel as RoundActive, Column as RoundColumn, Entity as RoundEntity, RoundPurpose,
    RoundStatus,
};
use crate::test::common::connect_test_db;
use crate::worker::questionnaire::{
    QuestionDraft, SuspendContext, SuspendSnapshot, ensure_rounds_on_suspend, summarize_answered,
};

/// 两挂起调用三题的标准快照（call-a 两题 + call-b 一题，question_key 含缺省回退下标）
fn snapshots_v1() -> Vec<SuspendSnapshot> {
    vec![
        SuspendSnapshot {
            tool_use_id: "call-a".to_string(),
            purpose: RoundPurpose::Ask,
            questions: vec![
                QuestionDraft {
                    key: "q1".to_string(),
                    text: "部署环境？".to_string(),
                    options: Some(vec!["政务云".to_string(), "自建".to_string()]),
                    multi_select: false,
                    display_text: None,
                    display_options: None,
                },
                QuestionDraft {
                    key: "q2".to_string(),
                    text: "用户规模？".to_string(),
                    options: None,
                    multi_select: false,
                    display_text: None,
                    display_options: None,
                },
            ],
        },
        SuspendSnapshot {
            tool_use_id: "call-b".to_string(),
            purpose: RoundPurpose::Ask,
            questions: vec![QuestionDraft {
                key: "0".to_string(),
                text: "预算范围？".to_string(),
                options: Some(vec!["10 万内".to_string()]),
                multi_select: false,
                display_text: None,
                display_options: None,
            }],
        },
    ]
}

#[tokio::test]
async fn suspend_creates_round_with_flat_items() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let run_id = next_id();

    ensure_rounds_on_suspend(
        &db,
        SuspendContext {
            project_id,
            run_id,
            batch: 1,
            turn: Some(2),
            summary: Some("等待你的回答 0/3"),
            purpose: RoundPurpose::Ask,
        },
        &snapshots_v1(),
    )
    .await
    .expect("出卷");

    let rounds = RoundEntity::find()
        .filter(RoundColumn::RunId.eq(run_id))
        .all(&*db)
        .await
        .expect("查询轮次");
    assert_eq!(rounds.len(), 1);
    let round = &rounds[0];
    assert_eq!(round.status, RoundStatus::Collecting);
    assert_eq!(round.batch, 1);
    assert_eq!(round.turn, Some(2));
    assert_eq!(round.summary.as_deref(), Some("等待你的回答 0/3"));
    assert_eq!(
        round.tool_use_ids,
        json!(["call-a", "call-b"]),
        "tool_use_ids 是 Resume decisions 生成依据"
    );

    // 跨调用扁平化展开：sort_order 连续，question_key 缺省回退下标
    let mut items = ItemEntity::find()
        .filter(ItemColumn::RoundId.eq(round.id))
        .all(&*db)
        .await
        .expect("查询题目");
    assert_eq!(items.len(), 3);
    assert!(items.iter().all(|i| i.status == ItemStatus::Unanswered));
    items.sort_by_key(|i| i.sort_order);
    let keys: Vec<&str> = items.iter().map(|i| i.question_key.as_str()).collect();
    assert_eq!(keys, ["q1", "q2", "0"]);

    // 进度 0/3
    let (answered, total) = crate::worker::questionnaire::round_progress(&db, round.id)
        .await
        .expect("进度");
    assert_eq!((answered, total), (0, 3));
}

#[tokio::test]
async fn suspend_retry_is_idempotent() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let run_id = next_id();

    ensure_rounds_on_suspend(
        &db,
        SuspendContext {
            project_id,
            run_id,
            batch: 1,
            turn: None,
            summary: None,
            purpose: RoundPurpose::Ask,
        },
        &snapshots_v1(),
    )
    .await
    .expect("首次出卷");
    // job 重试/重放：同 tool_use_ids 集合 → 不重复出卷
    ensure_rounds_on_suspend(
        &db,
        SuspendContext {
            project_id,
            run_id,
            batch: 1,
            turn: None,
            summary: None,
            purpose: RoundPurpose::Ask,
        },
        &snapshots_v1(),
    )
    .await
    .expect("重放出卷");

    let rounds = RoundEntity::find()
        .filter(RoundColumn::RunId.eq(run_id))
        .all(&*db)
        .await
        .expect("查询轮次");
    assert_eq!(rounds.len(), 1, "幂等键 = run_id + tool_use_ids 集合");
}

#[tokio::test]
async fn second_suspend_keeps_rounds_parallel_collecting() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let run_id = next_id();

    ensure_rounds_on_suspend(
        &db,
        SuspendContext {
            project_id,
            run_id,
            batch: 1,
            turn: None,
            summary: None,
            purpose: RoundPurpose::Ask,
        },
        &snapshots_v1(),
    )
    .await
    .expect("第一次出卷");

    // 同 run 二次 ask_user（ADR-010 多卷并行）：tool_use_ids 不同 → 新轮 collecting，
    // 旧轮保持 collecting 不被取代
    let v2 = vec![SuspendSnapshot {
        tool_use_id: "call-c".to_string(),
        purpose: RoundPurpose::Ask,
        questions: vec![QuestionDraft {
            key: "q3".to_string(),
            text: "交付时间？".to_string(),
            options: None,
            multi_select: false,
            display_text: None,
            display_options: None,
        }],
    }];
    ensure_rounds_on_suspend(
        &db,
        SuspendContext {
            project_id,
            run_id,
            batch: 1,
            turn: None,
            summary: None,
            purpose: RoundPurpose::Ask,
        },
        &v2,
    )
    .await
    .expect("第二次出卷");

    let rounds = RoundEntity::find()
        .filter(RoundColumn::RunId.eq(run_id))
        .all(&*db)
        .await
        .expect("查询轮次");
    assert_eq!(rounds.len(), 2, "多卷并行（溯源全量保留）");
    assert!(
        rounds.iter().all(|r| r.status == RoundStatus::Collecting),
        "新旧轮均独立收集：{:?}",
        rounds.iter().map(|r| r.status.clone()).collect::<Vec<_>>()
    );
    let mut total_items = 0usize;
    for r in &rounds {
        let count = ItemEntity::find()
            .filter(ItemColumn::RoundId.eq(r.id))
            .count(&*db)
            .await
            .expect("题目数") as usize;
        total_items += count;
    }
    assert_eq!(total_items, 4, "两轮题目各自独立落库（3+1）");
}

#[tokio::test]
async fn summarize_answered_builds_digest_with_skip_marker() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();

    // 无已提交轮次 → None
    assert!(
        summarize_answered(&db, project_id)
            .await
            .expect("摘要")
            .is_none()
    );

    let now = now_millis();
    let run_id = next_id();
    let round_id = next_id();
    RoundActive {
        id: Set(round_id),
        project_id: Set(project_id),
        run_id: Set(run_id),
        batch: Set(1),
        turn: Set(None),
        summary: Set(None),
        status: Set(RoundStatus::Submitted),
        tool_use_ids: Set(json!(["call-a"])),
        purpose: Set(RoundPurpose::Ask),
        baseline_id: Set(None),
        created_at: Set(now),
        submitted_at: Set(Some(now)),
    }
    .insert(&*db)
    .await
    .expect("建轮次");
    for (key, text, status, answer) in [
        (
            "q1",
            "部署环境？",
            ItemStatus::Answered,
            Some("政务云".to_string()),
        ),
        ("q2", "预算范围？", ItemStatus::Skipped, None),
    ] {
        ItemActive {
            id: Set(next_id()),
            round_id: Set(round_id),
            project_id: Set(project_id),
            question_key: Set(key.to_string()),
            sort_order: Set(0),
            question: Set(text.to_string()),
            options: Set(None),
            multi_select: Set(false),
            answer: Set(answer),
            answer_text: Set(None),
            status: Set(status),
            display_question: Set(None),
            display_options: Set(None),
            display_answer: Set(None),
            answer_source: Set(None),
            created_at: Set(now),
            answered_at: Set(Some(now)),
        }
        .insert(&*db)
        .await
        .expect("建题目");
    }

    let digest = summarize_answered(&db, project_id)
        .await
        .expect("摘要")
        .expect("有已提交轮次应出摘要");
    assert!(digest.contains("部署环境？：政务云"), "答案行：{digest}");
    assert!(
        digest.contains("预算范围？：（用户跳过）"),
        "skip 口径与 tool_result 一致：{digest}"
    );
    // 轮次 id 标注：Agent 溯源（requirement_write kind=questionnaire）的 ref_id 唯一来源
    assert!(
        digest.contains(&format!("【问卷轮 {round_id}】")),
        "每轮摘要必须带【问卷轮 id】标注：{digest}"
    );
}

/// 快照带 display 字段（翻译者回填）→ display 三列落库（ADR-016）
#[tokio::test]
async fn suspend_writes_display_columns() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let run_id = next_id();
    let mut snaps = snapshots_v1();
    // 模拟 runner 翻译回填：逐题填 display（顺序 = 快照扁平化顺序）
    let translations = [
        (
            "部署环境您打算怎么弄？",
            Some(vec!["装在自己服务器上", "直接用云上版本", "你帮我定"]),
        ),
        ("大概有多少人会一起用？", None),
        (
            "预算这块您心里有个数吗？",
            Some(vec!["十万以内", "你帮我定"]),
        ),
    ];
    let mut idx = 0usize;
    for snap in &mut snaps {
        for q in &mut snap.questions {
            q.display_text = Some(translations[idx].0.to_string());
            q.display_options = translations[idx]
                .1
                .as_ref()
                .map(|o| o.iter().map(|s| s.to_string()).collect());
            idx += 1;
        }
    }

    ensure_rounds_on_suspend(
        &db,
        SuspendContext {
            project_id,
            run_id,
            batch: 1,
            turn: None,
            summary: None,
            purpose: RoundPurpose::Ask,
        },
        &snaps,
    )
    .await
    .expect("出卷");

    let items: Vec<_> = ItemEntity::find()
        .filter(
            ItemColumn::RoundId.eq(RoundEntity::find()
                .filter(RoundColumn::RunId.eq(run_id))
                .one(&*db)
                .await
                .expect("查轮次")
                .expect("轮次存在")
                .id),
        )
        .all(&*db)
        .await
        .expect("查题目");
    let mut items = items;
    items.sort_by_key(|i| i.sort_order);
    assert_eq!(items.len(), 3);
    assert_eq!(
        items[0].display_question.as_deref(),
        Some("部署环境您打算怎么弄？")
    );
    assert_eq!(
        items[0]
            .display_options
            .as_ref()
            .and_then(|v| v.as_array())
            .map(|a| a.len()),
        Some(3),
        "display_options 含逃生选项整组落库"
    );
    assert_eq!(
        items[1].display_question.as_deref(),
        Some("大概有多少人会一起用？")
    );
    assert!(items[1].display_options.is_none(), "无选项题仅落题面");
    assert!(
        items.iter().all(|i| i.display_answer.is_none()),
        "出卷时答案列为空"
    );
}

/// 翻译回退路径（display 全 None）→ display 列 NULL，前端 fallback 原版
#[tokio::test]
async fn suspend_without_translation_keeps_null() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let project_id = next_id();
    let run_id = next_id();
    // snapshots_v1 未回填 display（回退原版语义）
    ensure_rounds_on_suspend(
        &db,
        SuspendContext {
            project_id,
            run_id,
            batch: 1,
            turn: None,
            summary: None,
            purpose: RoundPurpose::Ask,
        },
        &snapshots_v1(),
    )
    .await
    .expect("出卷");

    let items = ItemEntity::find()
        .filter(ItemColumn::ProjectId.eq(project_id))
        .all(&*db)
        .await
        .expect("查题目");
    assert_eq!(items.len(), 3);
    assert!(
        items.iter().all(|i| i.display_question.is_none()
            && i.display_options.is_none()
            && i.display_answer.is_none()),
        "回退路径 display 三列全 NULL"
    );
}
