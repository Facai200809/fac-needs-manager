//! questionnaire_models：问卷双表实体/迁移冒烟（FDE_TEST_DATABASE_URL 活体库）
//!
//! 覆盖目标: src::shared::models::questionnaire_round / questionnaire_item

use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use serde_json::json;

use crate::shared::models::base::{next_id, now_millis};
use crate::shared::models::questionnaire_item::{
    ActiveModel as ItemActive, Entity as ItemEntity, ItemStatus,
};
use crate::shared::models::questionnaire_round::{
    ActiveModel as RoundActive, Entity as RoundEntity, RoundStatus,
};
use crate::test::common::connect_test_db;

#[tokio::test]
async fn questionnaire_round_and_items_roundtrip() {
    let Some(db) = connect_test_db().await else {
        return;
    };
    let now = now_millis();
    let project_id = next_id();
    let round_id = next_id();

    RoundActive {
        id: Set(round_id),
        project_id: Set(project_id),
        run_id: Set(next_id()),
        batch: Set(1),
        turn: Set(Some(2)),
        summary: Set(Some("等待你的回答 0/2".to_string())),
        status: Set(RoundStatus::Collecting),
        tool_use_ids: Set(json!(["call-a", "call-b"])),
        purpose: Set(crate::shared::models::questionnaire_round::RoundPurpose::Ask),
        baseline_id: Set(None),
        created_at: Set(now),
        submitted_at: Set(None),
    }
    .insert(&*db)
    .await
    .expect("插入轮次");

    for (key, order) in [("q1", 0), ("0", 1)] {
        ItemActive {
            id: Set(next_id()),
            round_id: Set(round_id),
            project_id: Set(project_id),
            question_key: Set(key.to_string()),
            sort_order: Set(order),
            question: Set(format!("问题 {key}")),
            options: Set(Some(json!(["选项A", "选项B"]))),
            multi_select: Set(order == 0),
            answer: Set(None),
            answer_text: Set(None),
            status: Set(ItemStatus::Unanswered),
            display_question: Set(None),
            display_options: Set(None),
            display_answer: Set(None),
            answer_source: Set(None),
            created_at: Set(now),
            answered_at: Set(None),
        }
        .insert(&*db)
        .await
        .expect("插入题目");
    }

    // 轮次读取 + 枚举回环
    let round = RoundEntity::find_by_id(round_id)
        .one(&*db)
        .await
        .expect("查询轮次")
        .expect("轮次应存在");
    assert_eq!(round.status, RoundStatus::Collecting);
    assert_eq!(round.status.as_str(), "collecting");
    assert_eq!(round.tool_use_ids.as_array().map(|a| a.len()), Some(2));

    // 题目按 sort_order 读取 + 状态流转
    let mut items = ItemEntity::find()
        .filter(crate::shared::models::questionnaire_item::Column::RoundId.eq(round_id))
        .all(&*db)
        .await
        .expect("查询题目");
    assert_eq!(items.len(), 2);
    items.sort_by_key(|i| i.sort_order);
    assert_eq!(items[0].question_key, "q1");
    assert!(items[0].multi_select, "multi_select 落库（历史回显语义）");
    assert!(!items[1].multi_select, "question_id 缺省回退下标字符串");

    let answered = items[0].clone();
    let active = crate::shared::models::questionnaire_item::ActiveModel {
        id: Set(answered.id),
        status: Set(ItemStatus::Answered),
        answer: Set(Some("选项A".to_string())),
        answered_at: Set(Some(now_millis())),
        ..Default::default()
    };
    active.update(&*db).await.expect("更新题目状态");
    let updated = ItemEntity::find_by_id(answered.id)
        .one(&*db)
        .await
        .expect("查询题目")
        .expect("题目应存在");
    assert_eq!(updated.status, ItemStatus::Answered);
    assert_eq!(updated.status.as_str(), "answered");
}
