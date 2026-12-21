"use client";

//! devl prompt-bar 适配版（第一顺位纪律：复用 devl 组件而非自造）
//!
//! 保留原组件：自增高 textarea、coss Menu 模型选择（RadioGroup）、motion 动画发送键、
//! 卡片容器聚焦态。
//! 裁掉演示功能：假附件 Menu（fakeFiles）、审批开关、VoiceButton、apps chips 行、
//! transcript —— 这些依赖 v1 后端不具备的能力，留空壳只会误导。
//! 载荷简化：onSend(text, modelId)；modelId 为空串表示走服务端默认配置。

import { ArrowUpIcon, ChevronDownIcon, HourglassIcon } from "lucide-react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { type KeyboardEvent, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { Card } from "@/components/ui/card";
import { Spinner } from "@/components/ui/spinner";
import {
  Menu,
  MenuGroup,
  MenuGroupLabel,
  MenuPopup,
  MenuRadioGroup,
  MenuRadioItem,
  MenuTrigger,
} from "@/components/ui/menu";
import { cn } from "@/lib/utils";

export interface PromptBarModel {
  id: string;
  name: string;
  hint?: string;
}

export interface PromptBarProps {
  placeholder?: string;
  models?: PromptBarModel[];
  defaultModel?: string;
  /** 预填文本（变化时写入输入框，如"修改意见"宏跨页传递；不清空，用户可继续编辑） */
  prefill?: string;
  /** 提交中：禁用发送键并显示 Spinner（防重复发送） */
  busy?: boolean;
  /** agent 运行中：禁输入，prompt-bar 渐变霓虹流动边框 + 同步变色呼吸 shadow + 发送键 Spinner */
  running?: boolean;
  /** agent 等待作答：静态等待图标提示，输入与发送均不锁（纯文本答复是合法 Resume 通道） */
  waiting?: boolean;
  onSend?: (text: string, modelId: string) => void;
  className?: string;
}

const easeOut = [0.23, 1, 0.32, 1] as const;
const press = "transition-[color,background-color,border-color,scale] duration-150 ease-out active:scale-[0.97]";
const menuMotion =
  "transition-[scale,opacity] duration-150 ease-out data-ending-style:scale-95 data-starting-style:scale-95 data-ending-style:opacity-0 data-starting-style:opacity-0";

export function PromptBar({
  placeholder = "输入消息，Enter 发送…",
  models = [],
  defaultModel,
  prefill,
  busy = false,
  running = false,
  waiting = false,
  onSend,
  className,
}: PromptBarProps) {
  const reduce = useReducedMotion();
  const inputId = useId();
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const [text, setText] = useState("");
  const [model, setModel] = useState(defaultModel ?? models[0]?.id ?? "");
  const [sent, setSent] = useState(0);

  // 预填（跨页宏）：变化即写入输入框，不覆盖用户后续编辑
  useEffect(() => {
    if (prefill != null && prefill !== "") {
      setText(prefill);
    }
  }, [prefill]);

  const canSend = text.trim().length > 0 && !busy && !running;
  const current = models.find((m) => m.id === model);

  useLayoutEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = "0px";
    el.style.height = `${Math.min(el.scrollHeight, 168)}px`;
  }, [text]);

  const send = () => {
    if (!canSend) return;
    onSend?.(text.trim(), model);
    setText("");
    setSent((s) => s + 1);
  };

  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      send();
    }
  };

  const toolBtn = cn(
    "inline-flex h-8 shrink-0 items-center gap-1.5 rounded-full px-2.5 text-muted-foreground text-xs outline-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring data-popup-open:bg-accent data-popup-open:text-foreground",
    press,
  );

  return (
    <div className={cn("relative w-full", className)}>
      {/* running 特效：渐变霓虹流动——四色渐变盘绕边框连续流转，底下衬满环渐变；Card 盖住盘心中段只留边缘光 */}
      {running && (
        <div
          aria-hidden
          className="pointer-events-none absolute -inset-[1.5px] overflow-hidden rounded-[calc(var(--radius-2xl)+1.5px)] [filter:drop-shadow(0_0_5px_rgb(227_181_255/0.6))]"
        >
          <div
            className={cn(
              "absolute left-1/2 top-1/2 aspect-square w-[320%] -translate-x-1/2 -translate-y-1/2",
              !reduce && "animate-[spin_4s_linear_infinite]",
            )}
            style={{
              background:
                "conic-gradient(from 0deg, #feb5ff 0%, #e3b5ff 30%, #c1c0ff 60%, #abd5ff 85%, #feb5ff 100%)",
            }}
          />
        </div>
      )}
      <Card
        className={cn(
          "@container border-0 p-2 shadow transition-[box-shadow] duration-150 after:pointer-events-none after:absolute after:inset-0 after:rounded-[inherit] after:shadow-[0_-1px_2px_--theme(--color-black/3%)] dark:after:shadow-[0_1px_2px_--theme(--color-white/4%)] has-[textarea:focus-visible]:shadow-lg",
          running &&
            "animate-[neon-breath_4s_linear_infinite] motion-reduce:animate-none motion-reduce:shadow-[0_0_18px_-4px_--theme(--color-purple-500/45%)]",
        )}
      >
        <label className="sr-only" htmlFor={inputId}>
          Message
        </label>
        <textarea
          className="block max-h-42 min-h-22 w-full resize-none bg-transparent px-2 py-1.5 text-sm leading-6 outline-none placeholder:text-muted-foreground/70 disabled:cursor-not-allowed disabled:opacity-60"
          disabled={running}
          id={inputId}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={onKeyDown}
          placeholder={running ? "Agent 正在思考，稍候再输入…" : placeholder}
          ref={textareaRef}
          rows={1}
          value={text}
        />

        <div className="mt-1 flex items-center gap-1">
          {models.length > 0 && (
            <Menu>
              <MenuTrigger className={toolBtn} disabled={running}>
                <span className="font-medium">{current?.name ?? "模型"}</span>
                <ChevronDownIcon className="size-3.5 transition-[rotate] duration-200 ease-out in-data-popup-open:rotate-180" />
              </MenuTrigger>
              <MenuPopup align="start" className={cn("min-w-52", menuMotion)} side="top" sideOffset={8}>
                <MenuGroup>
                  <MenuGroupLabel>会话模型</MenuGroupLabel>
                  <MenuRadioGroup onValueChange={(v) => setModel(String(v))} value={model}>
                    {models.map((m) => (
                      <MenuRadioItem key={m.id} value={m.id}>
                        <span className="flex w-full items-center justify-between gap-4">
                          {m.name}
                          {m.hint && <span className="text-muted-foreground text-xs">{m.hint}</span>}
                        </span>
                      </MenuRadioItem>
                    ))}
                  </MenuRadioGroup>
                </MenuGroup>
              </MenuPopup>
            </Menu>
          )}

          <div className="ms-auto flex items-center gap-1.5">
            {/* waiting 态：静态等待图标（不锁输入，纯文本答复可直接发送） */}
            {waiting && (
              <span
                className="flex items-center gap-1.5 text-warning text-xs"
                title="Agent 等待你的回答，可直接输入答复发送"
              >
                <HourglassIcon aria-hidden className="size-3.5" />
                等待回答
              </span>
            )}
            <motion.button
              animate={{ scale: canSend || reduce ? 1 : 0.9 }}
              aria-label="发送消息"
              className={cn(
                "relative grid size-8 shrink-0 place-items-center overflow-hidden rounded-full outline-none transition-[color,background-color] duration-200 ease-out focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-card",
                canSend ? "bg-primary text-primary-foreground" : "bg-muted text-muted-foreground/60",
              )}
              disabled={!canSend}
              onClick={send}
              transition={{ duration: 0.2, ease: easeOut }}
              type="button"
              whileTap={canSend ? { scale: 0.94, transition: { duration: 0.1 } } : undefined}
            >
              <AnimatePresence initial={false} mode="popLayout">
                <motion.span
                  animate={{ y: 0, opacity: 1 }}
                  className="grid"
                  exit={reduce ? { opacity: 0 } : { y: -22, opacity: 0 }}
                  initial={reduce ? { opacity: 0 } : { y: 22, opacity: 0 }}
                  key={busy || running ? "busy" : sent}
                  transition={{ duration: 0.25, ease: easeOut }}
                >
                  {busy || running ? (
                    <Spinner className="size-4" />
                  ) : (
                    <ArrowUpIcon className="size-4" />
                  )}
                </motion.span>
              </AnimatePresence>
            </motion.button>
          </div>
        </div>
      </Card>
    </div>
  );
}
