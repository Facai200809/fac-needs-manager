//! JobQueue 装配：队列 SQL 已收敛在 shared::queue::PgJobQueue，本文件只做装配无 SQL

pub use crate::shared::queue::{pg_queue, JobQueue, NewJob, PgJobQueue};
