//! 跨页一次性传递 key（sessionStorage 载体）
//!
//! - 修改意见宏：RequirementsPage 抽屉 → ChatPage 输入框预填（不自动发送，
//!   用户未完成的草稿，一次性消费后即清除；不经 URL（长文本转义脏）、
//!   不经全局 store（跨项目残留））
//! - 跳转卡：ChatPage 提示卡 → RequirementsPage 打开对应条目抽屉

/** 修改意见宏预填文本 key */
export const pendingPromptKey = (pid: number) => `pendingRequirementPrompt:${pid}`

/** 指定打开的需求条目抽屉 key */
export const openRequirementKey = (pid: number) => `openRequirementId:${pid}`
