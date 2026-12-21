"use client";

//! 工具调用聚合标签：把一轮里连续的 tool_use 折叠成「已调用：别名 ×N」的标签行。
//! toolName → 展示元信息（图标 / 中文别名 / 徽标色）映射字典（做法对齐 fac-ai-panel 的
//! tool-call-renderer.tsx），未收录的工具回退显示原始名 + 默认扳手图标。
//! - ToolCallGroup：落定消息用，点击标签展开逐次调用详情（入参 + 结果）
//! - ToolTagRow：SSE live 流用（流里只有工具名、无 args/result），纯展示不可展开

import {
  FileTextIcon,
  FolderOpenIcon,
  GitBranchIcon,
  LockIcon,
  MessageCircleQuestionIcon,
  PackagePlusIcon,
  PenLineIcon,
  SearchIcon,
  WrenchIcon,
} from "lucide-react";
import { useState, type ReactNode } from "react";
import { badgeVariants, type BadgeProps } from "@/components/ui/badge";
import { cn } from "@/lib/utils";

/** 单次工具调用（tool_use + 配对 result 已聚合；result 为 null 表示尚未返回） */
export interface ToolCallItem {
  key: string;
  name: string;
  input: unknown;
  result: { content: string; isError: boolean } | null;
}

/** live 流的按名计数（无 args/result，仅展示） */
export interface ToolTagCount {
  name: string;
  count: number;
  /** 是否仍有未返回的调用（黄） */
  pending?: boolean;
  /** 是否含失败调用（红） */
  error?: boolean;
}

type BadgeVariant = NonNullable<BadgeProps["variant"]>;

/** 工具名 → 展示元信息字典：新增工具在此登记即可 */
const toolNameMap: Record<
  string,
  { icon: ReactNode; alias: string; variant: BadgeVariant }
> = {
  parse_document: { icon: <FileTextIcon />, alias: "文档解析", variant: "info" },
  workspace_files: {
    icon: <FolderOpenIcon />,
    alias: "文件操作",
    variant: "secondary",
  },
  ask_user: {
    icon: <MessageCircleQuestionIcon />,
    alias: "用户提问",
    variant: "warning",
  },
  baseline_create: {
    icon: <GitBranchIcon />,
    alias: "基线创建",
    variant: "info",
  },
  baseline_query: {
    icon: <SearchIcon />,
    alias: "基线查询",
    variant: "info",
  },
  requirement_query: {
    icon: <SearchIcon />,
    alias: "需求查询",
    variant: "info",
  },
  requirement_write: {
    icon: <PenLineIcon />,
    alias: "需求写入",
    variant: "success",
  },
  artifact_registry: {
    icon: <PackagePlusIcon />,
    alias: "产物登记",
    variant: "info",
  },
  baseline_seal: { icon: <LockIcon />, alias: "基线收口", variant: "warning" },
};

/** 未收录工具的回退元信息：显示原始名 + 默认扳手图标 */
function getToolMeta(name: string) {
  return (
    toolNameMap[name] ?? {
      icon: <WrenchIcon />,
      alias: name,
      variant: "outline" as BadgeVariant,
    }
  );
}

/** 标签状态 → 徽标配色：pending 黄 > 含失败红 > 字典映射色 */
function badgeVariantOf(meta: { variant: BadgeVariant }, pending?: boolean, hasErr?: boolean): BadgeVariant {
  if (pending) return "warning";
  if (hasErr) return "error";
  return meta.variant;
}

/** 单个「别名 ×N」徽标 */
function ToolBadge({
  name,
  count,
  pending,
  hasErr,
  onClick,
  open,
}: {
  name: string;
  count: number;
  pending?: boolean;
  hasErr?: boolean;
  onClick?: () => void;
  open?: boolean;
}) {
  const meta = getToolMeta(name);
  const cls = cn(
    badgeVariants({
      size: "sm",
      variant: badgeVariantOf(meta, pending, hasErr),
    }),
  );
  const content = (
    <>
      {meta.icon}
      {meta.alias}
      <span className="opacity-70">× {count}</span>
    </>
  );
  if (!onClick) {
    return <span className={cls}>{content}</span>;
  }
  return (
    <button aria-expanded={open} className={cn(cls, "cursor-pointer")} onClick={onClick} type="button">
      {content}
    </button>
  );
}

/** 格式化 JSON（解析失败回退原始文本） */
function formatJson(value: unknown): string {
  try {
    return JSON.stringify(value, null, 2);
  } catch {
    return String(value);
  }
}

const preCls = "overflow-x-auto rounded-md bg-code p-2.5 font-mono text-xs";

/**
 * 落定消息用：一组连续工具调用的聚合标签行。
 * 按 toolName 归组计数渲染「别名 ×N」徽标；点击徽标在下方展开该工具的逐次调用详情。
 */
export function ToolCallGroup({ calls }: { calls: ToolCallItem[] }) {
  const [openName, setOpenName] = useState<string | null>(null);

  // 按 toolName 归组（保持首次出现顺序）
  const groups: { name: string; items: ToolCallItem[] }[] = [];
  for (const c of calls) {
    const g = groups.find((x) => x.name === c.name);
    if (g) g.items.push(c);
    else groups.push({ name: c.name, items: [c] });
  }

  const openGroup = groups.find((x) => x.name === openName);

  return (
    <div className="space-y-1.5">
      <div className="flex flex-wrap items-center gap-1.5">
        <span className="text-xs text-muted-foreground select-none">已调用</span>
        {groups.map((g) => (
          <ToolBadge
            hasErr={g.items.some((c) => c.result?.isError)}
            key={g.name}
            name={g.name}
            count={g.items.length}
            onClick={() => setOpenName(openName === g.name ? null : g.name)}
            open={openName === g.name}
            pending={g.items.some((c) => c.result == null)}
          />
        ))}
      </div>
      {openGroup && (
        <div className="space-y-1.5">
          {openGroup.items.map((c, idx) => (
            <div className="space-y-1" key={c.key}>
              <p className="text-muted-foreground text-xs select-none">
                {getToolMeta(openGroup.name).alias} #{idx + 1}
              </p>
              {c.input != null && Object.keys(c.input as object).length > 0 && (
                <pre className={preCls}>{`args: ${formatJson(c.input)}`}</pre>
              )}
              {c.result ? (
                <pre className={preCls}>
                  {c.result.isError
                    ? `失败: ${c.result.content}`
                    : `result: ${c.result.content}`}
                </pre>
              ) : (
                <p className="text-muted-foreground text-xs">执行中…</p>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/**
 * SSE live 流用：按名计数的纯展示标签行（流里只有工具名，无详情可展开）。
 */
export function ToolTagRow({ counts }: { counts: ToolTagCount[] }) {
  if (counts.length === 0) return null;
  return (
    <div className="flex flex-wrap items-center gap-1.5">
      <span className="text-xs text-muted-foreground select-none">已调用</span>
      {counts.map((c) => (
        <ToolBadge hasErr={c.error} key={c.name} name={c.name} count={c.count} pending={c.pending} />
      ))}
    </div>
  );
}
