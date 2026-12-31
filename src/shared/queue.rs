//! 队列操作 trait 与 PG 适配器（ADR-003）
//!
//! 全部队列 SQL（含 `FOR UPDATE SKIP LOCKED`）收敛在本文件 PgJobQueue impl 内——
//! 这是 domain-extra-rule §1 的豁免点；gateway/agent/worker 出现队列 SQL 会被静态检测拦截。

use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseBackend, DatabaseConnection,
    EntityTrait, FromQueryResult, QueryFilter, Statement, TransactionTrait,
};
use serde_json::Value;

use crate::shared::models;
use crate::shared::models::base::{next_id, now_millis};

// 队列实体类型别名（经 models 模块限定，保持 import 行干净）
type JobModel = models::agent_run_job::Model;
type JobActiveModel = models::agent_run_job::ActiveModel;
type JobEntity = models::agent_run_job::Entity;
type JobColumn = models::agent_run_job::Column;

/// 入队参数
#[derive(Clone, Debug)]
pub struct NewJob {
    pub project_id: i64,
    pub kind: models::agent_run_job::JobKind,
    pub payload: Option<Value>,
}

/// 队列操作抽象（切 MQ 的唯一改造面）
#[async_trait::async_trait]
pub trait JobQueue: Send + Sync {
    /// 入队一个 job
    async fn enqueue(&self, job: NewJob) -> anyhow::Result<JobModel>;
    /// 原子 claim 一个 pending job（SKIP LOCKED，多 worker 并发安全）
    async fn claim(&self) -> anyhow::Result<Option<JobModel>>;
    /// 标记 job 完成（fencing：claimed_at 与当前行不符则 no-op，防孤儿任务覆盖活任务状态）
    async fn complete(&self, job_id: i64, claimed_at: Option<i64>) -> anyhow::Result<()>;
    /// 标记 job 失败（reason 记日志，v1 不落表；fencing 同 complete）
    async fn fail(&self, job_id: i64, claimed_at: Option<i64>, reason: &str) -> anyhow::Result<()>;
    /// stale 回收：claimed 超时未完成的 job 重新置 pending（崩溃恢复）
    async fn reclaim_stale(&self, older_than_ms: i64) -> anyhow::Result<u64>;
}

/// PG 队列适配器（唯一允许出现队列 SQL 的位置）
#[derive(Clone)]
pub struct PgJobQueue {
    db: DatabaseConnection,
}

impl PgJobQueue {
    /// 绑定数据库连接
    pub fn new(db: DatabaseConnection) -> Self {
        Self { db }
    }
}

#[async_trait::async_trait]
impl JobQueue for PgJobQueue {
    async fn enqueue(&self, job: NewJob) -> anyhow::Result<JobModel> {
        let now = now_millis();
        let active = JobActiveModel {
            id: sea_orm::Set(next_id()),
            project_id: sea_orm::Set(job.project_id),
            kind: sea_orm::Set(job.kind),
            payload: sea_orm::Set(job.payload),
            status: sea_orm::Set(models::agent_run_job::JobStatus::Pending),
            claimed_at: sea_orm::Set(None),
            created_at: sea_orm::Set(now),
            updated_at: sea_orm::Set(now),
        };
        Ok(active.insert(&self.db).await?)
    }

    async fn claim(&self) -> anyhow::Result<Option<JobModel>> {
        let now = now_millis();
        // 同项目互斥（ADR-017 决策 6，串行的唯一闸口）：排除"同项目已有 claimed job"
        // 的候选——DB 行级判定跨多 worker 进程成立，Summarize 与 Start/Resume 同表
        // 同状态机，互斥天然覆盖"总结期间不开 run、run 期间不总结"
        //
        // 并发根修复：READ COMMITTED 下并发 claim 语句互相看不到对方未提交的 claimed
        // 行，NOT IN 子查询会双双放行（同项目拿到两个 job）。事务级全局 advisory lock
        // 把 claim 串行化——claim 低频（毫秒级完成），全局锁无吞吐代价；锁随事务结束
        // 自动释放，崩溃无残留
        let tx = self.db.begin().await?;
        tx.execute_unprepared("SELECT pg_advisory_xact_lock(7020001)")
            .await?;
        // 唯一的 SKIP LOCKED claim SQL：按 created_at 先进先出，行锁避免多 worker 重复消费
        let sql = r#"
            UPDATE agent_run_jobs
            SET status = 'claimed', claimed_at = $1, updated_at = $1
            WHERE id = (
                SELECT id FROM agent_run_jobs
                WHERE status = 'pending'
                  AND project_id NOT IN (
                      SELECT project_id FROM agent_run_jobs WHERE status = 'claimed'
                  )
                ORDER BY created_at ASC
                LIMIT 1
                FOR UPDATE SKIP LOCKED
            )
            RETURNING *"#;
        let stmt = Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, [now.into()]);
        let row = tx.query_one_raw(stmt).await?;
        tx.commit().await?;
        match row {
            Some(row) => Ok(Some(JobModel::from_query_result(&row, "")?)),
            None => Ok(None),
        }
    }

    async fn complete(&self, job_id: i64, claimed_at: Option<i64>) -> anyhow::Result<()> {
        let now = now_millis();
        let mut q = JobEntity::update_many()
            .col_expr(JobColumn::Status, Expr::value("completed"))
            // token 一次性失效：terminal 后 claimed_at 清空，同 token 的后续 fail 不可能命中
            .col_expr(JobColumn::ClaimedAt, Expr::value(Option::<i64>::None))
            .col_expr(JobColumn::UpdatedAt, Expr::value(now))
            .filter(JobColumn::Id.eq(job_id));
        q = match claimed_at {
            Some(t) => q.filter(JobColumn::ClaimedAt.eq(t)),
            None => q.filter(JobColumn::ClaimedAt.is_null()),
        };
        q.exec(&self.db).await?;
        Ok(())
    }

    async fn fail(&self, job_id: i64, claimed_at: Option<i64>, reason: &str) -> anyhow::Result<()> {
        let now = now_millis();
        let mut q = JobEntity::update_many()
            .col_expr(JobColumn::Status, Expr::value("failed"))
            .col_expr(JobColumn::ClaimedAt, Expr::value(Option::<i64>::None))
            .col_expr(JobColumn::UpdatedAt, Expr::value(now))
            .filter(JobColumn::Id.eq(job_id));
        q = match claimed_at {
            Some(t) => q.filter(JobColumn::ClaimedAt.eq(t)),
            None => q.filter(JobColumn::ClaimedAt.is_null()),
        };
        q.exec(&self.db).await?;
        tracing::warn!(job_id, reason, "job 已标记失败");
        Ok(())
    }

    async fn reclaim_stale(&self, older_than_ms: i64) -> anyhow::Result<u64> {
        let cutoff = now_millis() - older_than_ms;
        // 判活信号（2026-12-30 事故修复）：同项目 run 每轮 persist 都会刷新 updated_at，
        // 近期有 run 活动即视为活跃 job 不回收——修复"claimed_at 一次性写入，任何超过
        // 阈值的 run 都被误判僵尸回收"导致的同项目并发重复 run。worker 真崩溃时 run
        // 停更，超过阈值照常回收，崩溃恢复语义不变。cutoff 为 i64 字面量内插，无绑定
        // 参数，规避语句缓存的 08P01 陷阱
        let liveness = format!(
            "NOT EXISTS (SELECT 1 FROM agent_runs r \
             WHERE r.project_id = agent_run_jobs.project_id AND r.updated_at > {cutoff})"
        );
        let res = JobEntity::update_many()
            .col_expr(JobColumn::Status, Expr::value("pending"))
            .col_expr(JobColumn::ClaimedAt, Expr::value(Option::<i64>::None))
            .col_expr(JobColumn::UpdatedAt, Expr::value(now_millis()))
            .filter(JobColumn::Status.eq(models::agent_run_job::JobStatus::Claimed))
            .filter(JobColumn::ClaimedAt.lt(cutoff))
            .filter(Expr::cust(liveness))
            .exec(&self.db)
            .await?;
        if res.rows_affected > 0 {
            tracing::info!(count = res.rows_affected, "回收 stale job");
        }
        Ok(res.rows_affected)
    }
}

/// 装配 PG 队列为 trait 对象（worker / gateway 共用入口）
pub fn pg_queue(db: DatabaseConnection) -> std::sync::Arc<dyn JobQueue> {
    std::sync::Arc::new(PgJobQueue::new(db))
}
