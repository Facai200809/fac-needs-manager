"use client";

//! 思考与执行过程：折叠面板（精简版）
//!
//! 头部单行：小状态图标 + 标题 · 步数 + 展开箭头；
//! 状态图标：done 绿勾 / error 红叉 / pending 黄警告 / active 紫色旋转环。
//! 容器与 prompt-bar 卡片同款：Card + border-0 + shadow + 单色上侧微阴影；
//! 随消息栏铺满 100% 宽。

import {
  CheckIcon,
  ChevronDownIcon,
  CircleAlertIcon,
  LoaderCircleIcon,
  XIcon,
} from "lucide-react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { useState, type ReactNode } from "react";
import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";

export interface ProcessStep {
  key: string;
  label: string;
  state: "done" | "active" | "pending" | "error";
  detail?: ReactNode;
  /** 自定义步骤主体：提供时替代 label 段落渲染（如工具调用的聚合标签行） */
  content?: ReactNode;
}

export interface WorkingProcessProps {
  title?: string;
  steps: ProcessStep[];
  /** 是否仍有进行中的步骤（控制头部图标） */
  running?: boolean;
  defaultOpen?: boolean;
  className?: string;
}

const spring = { type: "spring", stiffness: 380, damping: 32 } as const;

type StepState = ProcessStep["state"];

export function WorkingProcess({
  title = "思考与执行过程",
  steps,
  running = false,
  defaultOpen,
  className,
}: WorkingProcessProps) {
  const reduce = useReducedMotion();
  const [open, setOpen] = useState(defaultOpen ?? steps.some((s) => s.state === "active"));
  const hasError = steps.some((s) => s.state === "error");
  const hasPending = steps.some((s) => s.state === "pending");
  const activeLabel = steps.find((s) => s.state === "active")?.label;

  // 头部状态：进行中 > 有失败 > 停而未决 > 全部完成
  const headState: StepState = running
    ? "active"
    : hasError
      ? "error"
      : hasPending
        ? "pending"
        : "done";

  const summary = running
    ? (activeLabel ?? "进行中…")
    : `${steps.length} 步${hasError ? " · 有失败" : ""}`;

  return (
    <Card
      className={cn(
        "w-full overflow-hidden border-0 shadow rounded-lg duration-150",
        className,
      )}
    >
      <button
        aria-expanded={open}
        className="group/head flex w-full cursor-pointer items-center gap-2 rounded-lg px-2.5 py-1.5 text-start outline-none focus-visible:ring-2 focus-visible:ring-ring"
        onClick={() => setOpen((o) => !o)}
        type="button"
      >
        <StepMark state={headState} />
        <span className="min-w-0 flex-1 truncate text-xs text-muted-foreground">
          {title}
          <span className="mx-1.5 text-border select-none">·</span>
          {summary}
        </span>
        <motion.span
          animate={{ rotate: open ? 180 : 0 }}
          className="shrink-0 text-muted-foreground transition-colors duration-150 group-hover/head:text-foreground"
          transition={{ duration: reduce ? 0 : 0.2 }}
        >
          <ChevronDownIcon className="size-3.5" />
        </motion.span>
      </button>

      <AnimatePresence initial={false}>
        {open && (
          <motion.div
            animate={{ height: "auto", opacity: 1 }}
            className="overflow-hidden"
            exit={{ height: 0, opacity: 0 }}
            initial={{ height: 0, opacity: 0 }}
            transition={reduce ? { duration: 0 } : spring}
          >
            <ol className="mx-2.5 mb-2 space-y-1.5 border-t pt-2">
              {steps.map((step) => (
                <li className="flex items-start gap-2" key={step.key}>
                  <span className="mt-0.5 shrink-0">
                    <StepMark state={step.state} />
                  </span>
                  <div className="min-w-0 flex-1">
                    {step.content != null ? (
                      step.content
                    ) : (
                      <p
                        className={cn(
                          "text-xs leading-5",
                          step.state === "done" || step.state === "pending"
                            ? "text-muted-foreground"
                            : "text-foreground",
                        )}
                      >
                        {step.label}
                      </p>
                    )}
                    {step.detail != null && <div className="mt-1">{step.detail}</div>}
                  </div>
                </li>
              ))}
            </ol>
          </motion.div>
        )}
      </AnimatePresence>
    </Card>
  );
}

/** 小号状态图标：绿勾 / 红叉 / 黄警告 / 紫色旋转环 */
function StepMark({ state }: { state: StepState }) {
  const reduce = useReducedMotion();
  const cls = "size-3.5 shrink-0";
  if (state === "done") {
    return <CheckIcon aria-hidden className={cn(cls, "text-success")} strokeWidth={2.5} />;
  }
  if (state === "error") {
    return <XIcon aria-hidden className={cn(cls, "text-destructive")} strokeWidth={2.5} />;
  }
  if (state === "pending") {
    return <CircleAlertIcon aria-hidden className={cn(cls, "text-warning")} />;
  }
  return (
    <LoaderCircleIcon
      aria-hidden
      className={cn(cls, "text-purple-500", !reduce && "animate-spin")}
    />
  );
}
