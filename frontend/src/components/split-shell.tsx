//! SplitShell：Agent 工作台框架（来源 https://devl.dev/screens/split-shell ，devl 自有化改造）
//!
//! 三栏：左侧任务（对话轮次）+ 中间会话正文（children 注入）+ 右侧工作面板
//! （问卷 / 材料 / 产物 三个页签，可拖拽、方向键微调、双击复位宽度）。
//!
//! 对 devl 原版的适配：
//! - 文案中文化，品牌改为本项目（FDE 需求工作台）
//! - Sidebar 任务列表接入真实数据：onTaskSelect 回调（点击轮次定位消息）
//! - 头部面包屑可配置（breadcrumb），「重跑」按钮仅在传入 onReRun 时出现
//! - 已移除 devl 原版的内置演示内容（假对话/假工具调用/假网页）；工作面板
//!   页签暂为空态占位，待接入澄清问卷 / 项目材料 / 产出产物数据

import { AnimatePresence, LayoutGroup, MotionConfig, motion } from "motion/react";
import {
  CheckIcon,
  ChevronRightIcon,
  ListChecksIcon,
  LoaderCircleIcon,
  MenuIcon,
  HourglassIcon,
  PackageIcon,
  PanelLeftIcon,
  PanelRightIcon,
  PaperclipIcon,
  RotateCwIcon,
  XIcon,
} from "lucide-react";
import {
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { Button } from "@/components/ui/button";
import { Tabs, TabsList, TabsPanel, TabsTab } from "@/components/ui/tabs";
import { Tooltip, TooltipPopup, TooltipTrigger } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";
import brandLogoUrl from "@/assets/svgs/black-rect-logo.svg";

export interface WorkspaceTask {
  id: string;
  title: string;
  /** waiting = 停而等待用户作答（静态图标），running = 模型执行中（旋转） */
  state: "running" | "waiting" | "done" | "idle";
  time: string;
}

export interface SplitShellProps {
  /** 左侧任务（对话轮次）；不传显示空态提示 */
  tasks?: WorkspaceTask[];
  /** 点击左侧任务（接入历史轮次定位等） */
  onTaskSelect?: (task: WorkspaceTask) => void;
  /** 头部面包屑：root 为上级页名，title 为当前条目 */
  breadcrumb?: { root?: string; title?: string };
  /** 传入后头部出现「重跑」按钮 */
  onReRun?: () => void;
  /** 问卷页签内容（ADR-009：GET + SSE 增量数据源）；不传保留空态占位 */
  asksContent?: ReactNode;
  /** 问卷页签文案覆盖（interview 模式传「访谈」渲染题卡列表）；缺省「问卷」 */
  asksLabel?: string;
  /** 产物页签内容（ADR-012：GET + SSE 增量数据源）；不传保留空态占位 */
  artifactsContent?: ReactNode;
  /** 受控工作面板页签（占位条点击切页签等）；onPanelTabChange 同步内部切换 */
  panelTab?: string;
  onPanelTabChange?: (tab: string) => void;
  /** 面板初始宽度（px）；缺省取 40% 页宽 */
  defaultPanelWidth?: number;
  minPanelWidth?: number;
  maxPanelWidth?: number;
  /** 中栏会话正文 */
  children?: ReactNode;
  className?: string;
}

const spring = { type: "spring", stiffness: 420, damping: 38 } as const;

function Sidebar({
  tasks,
  onSelect,
  onClose,
  onCollapse,
}: {
  tasks: WorkspaceTask[];
  onSelect?: (task: WorkspaceTask) => void;
  onClose?: () => void;
  onCollapse?: () => void;
}) {
  const [active, setActive] = useState(tasks[0]?.id);
  const group = useId();
  return (
    <LayoutGroup id={group}>
      <div className="flex h-full min-h-0 flex-col">
        <div className="flex h-13 items-center gap-2 px-3">
          <img alt="FNM" className="size-7" src={brandLogoUrl} />
          <span className="font-semibold">FNM</span>
          <span className="text-muted-foreground text-xs">需求工作台</span>
          {onClose && (
            <Button aria-label="收起导航" className="ms-auto" onClick={onClose} size="icon-sm" variant="ghost">
              <XIcon />
            </Button>
          )}
          {onCollapse && (
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button aria-label="折叠侧栏" className={cn(!onClose && "ms-auto")} onClick={onCollapse} size="icon-sm" variant="ghost" />
                }
              >
                <PanelLeftIcon />
              </TooltipTrigger>
              <TooltipPopup>折叠侧栏</TooltipPopup>
            </Tooltip>
          )}
        </div>
        <div className="flex items-center justify-between px-5 pt-3 pb-1.5 text-muted-foreground text-xs">
          <span className="font-medium">对话轮次</span>
          <span className="tabular-nums">{tasks.length}</span>
        </div>
        <ul className="no-scrollbar flex min-h-0 flex-1 flex-col gap-0.5 overflow-y-auto px-2 pb-3">
          {tasks.length === 0 ? (
            <p className="px-3 py-6 text-center text-muted-foreground text-xs leading-5">
              对话轮次会随 Agent 运行出现在这里
            </p>
          ) : (
            tasks.map((t) => {
              const on = active === t.id;
              return (
                <li key={t.id}>
                  <button
                    aria-current={on ? "page" : undefined}
                    className={cn(
                      "relative flex h-9 w-full cursor-pointer items-center gap-2.5 rounded-lg px-3 text-left outline-none transition-transform focus-visible:ring-2 focus-visible:ring-ring active:scale-[0.98]",
                      on ? "text-foreground" : "text-muted-foreground hover:bg-accent hover:text-foreground",
                    )}
                    onClick={() => {
                      setActive(t.id);
                      onSelect?.(t);
                    }}
                    type="button"
                  >
                    {on && (
                      <motion.span
                        className="absolute inset-0 rounded-lg bg-card shadow-xs/5 ring-1 ring-border dark:bg-accent dark:ring-0"
                        layoutId="ws-task"
                        transition={spring}
                      />
                    )}
                    <span className="relative flex size-4 shrink-0 items-center justify-center">
                      {t.state === "running" ? (
                        <LoaderCircleIcon className="size-3.5 animate-spin text-info motion-reduce:animate-none" />
                      ) : t.state === "waiting" ? (
                        <HourglassIcon className="size-3.5 text-warning" />
                      ) : t.state === "done" ? (
                        <CheckIcon className="size-3.5 text-success" />
                      ) : (
                        <span className="size-1.5 rounded-full bg-muted-foreground/40" />
                      )}
                    </span>
                    <span className="relative min-w-0 flex-1 truncate">{t.title}</span>
                    <span className="relative text-muted-foreground text-xs tabular-nums">{t.time}</span>
                  </button>
                </li>
              );
            })
          )}
        </ul>
      </div>
    </LayoutGroup>
  );
}

/** 工作面板页签：问卷（澄清问答）/ 材料（项目资料）/ 产物（Agent 产出） */
const PANEL_TABS = [
  {
    value: "asks",
    label: "问卷",
    icon: ListChecksIcon,
    hint: "Agent 的澄清提问与你的回答会汇总在这里",
  },
  {
    value: "materials",
    label: "材料",
    icon: PaperclipIcon,
    hint: "上传与解析过的项目材料会显示在这里",
  },
  {
    value: "artifacts",
    label: "产物",
    icon: PackageIcon,
    hint: "Agent 产出的需求条目与文档产物会显示在这里",
  },
] as const;

function WorkPanel({
  onClose,
  asksContent,
  asksLabel,
  artifactsContent,
  panelTab,
  onPanelTabChange,
}: {
  onClose: () => void;
  asksContent?: ReactNode;
  asksLabel?: string;
  artifactsContent?: ReactNode;
  panelTab?: string;
  onPanelTabChange?: (tab: string) => void;
}) {
  const [localTab, setLocalTab] = useState<string>(PANEL_TABS[0].value);
  const tab = panelTab ?? localTab;
  return (
    <Tabs
      className="h-full min-h-0 gap-0"
      onValueChange={(v) => {
        setLocalTab(v as string);
        onPanelTabChange?.(v as string);
      }}
      value={tab}
    >
      <div className="flex h-13 shrink-0 items-center gap-2 border-b px-3">
        <TabsList className="no-scrollbar min-w-0 overflow-x-auto text-muted-foreground" size="sm">
          {PANEL_TABS.map(({ value, label, icon: Icon }) => (
            <TabsTab key={value} value={value}>
              <Icon />
              {value === "asks" && asksLabel ? asksLabel : label}
            </TabsTab>
          ))}
        </TabsList>
        <Button aria-label="收起工作面板" className="ms-auto" onClick={onClose} size="icon-sm" variant="ghost">
          <XIcon />
        </Button>
      </div>
      {PANEL_TABS.map(({ value, hint }) => (
        <TabsPanel className="no-scrollbar min-h-0 overflow-y-auto" key={value} value={value}>
          {value === "asks" && asksContent ? (
            asksContent
          ) : value === "artifacts" && artifactsContent ? (
            artifactsContent
          ) : (
            <p className="py-6 text-center text-muted-foreground text-xs leading-5">{hint}</p>
          )}
        </TabsPanel>
      ))}
    </Tabs>
  );
}

export function SplitShell({
  tasks = [],
  onTaskSelect,
  breadcrumb = { root: "需求工作台", title: "会话" },
  onReRun,
  asksContent,
  asksLabel,
  artifactsContent,
  panelTab,
  onPanelTabChange,
  defaultPanelWidth,
  minPanelWidth = 300,
  maxPanelWidth,
  children,
  className,
}: SplitShellProps) {
  const rootRef = useRef<HTMLDivElement>(null);
  const drawerRef = useRef<HTMLDivElement>(null);
  const [rootWidth, setRootWidth] = useState(1280);
  const [panelOpen, setPanelOpen] = useState(true);
  const [navOpen, setNavOpen] = useState(true);
  const [overlayOpen, setOverlayOpen] = useState(false);
  const [drawer, setDrawer] = useState(false);
  // 未显式传入时初始宽度取 40% 页宽（Enter/双击复位同口径，跟随窗口 resize 重算）
  const defaultW = defaultPanelWidth ?? Math.round(window.innerWidth * 0.4);
  const [width, setWidth] = useState(defaultW);
  const [dragging, setDragging] = useState(false);
  const panelId = useId();
  const drag = useRef<{ x: number; w: number } | null>(null);

  useEffect(() => {
    const el = rootRef.current;
    if (!el) return;
    const ro = new ResizeObserver(([entry]) => setRootWidth(entry.contentRect.width));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    if (drawer) drawerRef.current?.focus();
  }, [drawer]);

  const docked = rootWidth >= 1024;
  const navVisible = rootWidth >= 768;
  const sidebarWidth = navVisible && navOpen ? 240 : 0;
  // 未显式传入时的最大宽度默认 60vw（跟随窗口 resize 重算）
  const maxCap = maxPanelWidth ?? Math.round(window.innerWidth * 0.6);
  const maxW = Math.max(minPanelWidth, Math.min(maxCap, rootWidth - sidebarWidth - 400));
  const w = Math.min(Math.max(width, minPanelWidth), maxW);
  const showPanel = docked ? panelOpen : overlayOpen;

  const clamp = useCallback((v: number) => Math.min(Math.max(v, minPanelWidth), maxW), [minPanelWidth, maxW]);

  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { x: e.clientX, w };
    setDragging(true);
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    if (!drag.current) return;
    setWidth(clamp(drag.current.w + (drag.current.x - e.clientX)));
  };
  const onPointerUp = () => {
    drag.current = null;
    setDragging(false);
  };
  const onHandleKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const delta = e.shiftKey ? 64 : 16;
    if (e.key === "ArrowLeft") setWidth(clamp(w + delta));
    else if (e.key === "ArrowRight") setWidth(clamp(w - delta));
    else if (e.key === "Home") setWidth(maxW);
    else if (e.key === "End") setWidth(minPanelWidth);
    else if (e.key === "Enter") setWidth(clamp(defaultW));
    else return;
    e.preventDefault();
  };

  const togglePanel = () => (docked ? setPanelOpen((o) => !o) : setOverlayOpen((o) => !o));

  return (
    <MotionConfig reducedMotion="user">
      <div
        className={cn(
          "@container relative isolate flex h-full w-full bg-sidebar text-foreground text-sm",
          // 小屏保留裁剪（抽屉/浮层滑入动画）；桌面态放开，让卡片阴影画进外层页面边距
          !docked && "overflow-hidden",
          dragging && "cursor-col-resize select-none",
          className,
        )}
        onKeyDown={(e) => {
          if (e.key !== "Escape") return;
          if (drawer) setDrawer(false);
          else if (overlayOpen) setOverlayOpen(false);
        }}
        ref={rootRef}
      >
        <aside aria-label="侧栏" className="hidden shrink-0 @3xl:block">
          <motion.div
            animate={{ width: navOpen ? 240 : 0, opacity: navOpen ? 1 : 0 }}
            className="h-full overflow-hidden"
            initial={false}
            transition={spring}
          >
            <div className="h-full w-60">
              <Sidebar onCollapse={() => setNavOpen(false)} onSelect={onTaskSelect} tasks={tasks} />
            </div>
          </motion.div>
        </aside>

        <AnimatePresence>
          {drawer && (
            <>
              <motion.div
                animate={{ opacity: 1 }}
                aria-hidden
                className="absolute inset-0 z-40 bg-black/32 @3xl:hidden"
                exit={{ opacity: 0 }}
                initial={{ opacity: 0 }}
                onClick={() => setDrawer(false)}
              />
              <motion.div
                animate={{ x: 0 }}
                aria-label="导航"
                aria-modal="true"
                className="absolute inset-y-0 left-0 z-50 w-72 max-w-[85%] border-e bg-sidebar outline-none @3xl:hidden"
                exit={{ x: "-100%" }}
                initial={{ x: "-100%" }}
                ref={drawerRef}
                role="dialog"
                tabIndex={-1}
                transition={spring}
              >
                <Sidebar onClose={() => setDrawer(false)} onSelect={onTaskSelect} tasks={tasks} />
              </motion.div>
            </>
          )}
        </AnimatePresence>

        <div className="flex min-w-0 flex-1 @3xl:ps-2">
          <main
            className={cn(
              "flex min-w-0 flex-1 flex-col overflow-hidden border-0 bg-card @3xl:rounded-2xl @3xl:shadow-xs/5",
              dragging && "pointer-events-none",
            )}
          >
            <header className="flex h-13 shrink-0 items-center gap-2 border-b px-3 @3xl:px-4">
              <Button
                aria-label="打开导航"
                className="@3xl:hidden"
                onClick={() => setDrawer(true)}
                size="icon-sm"
                variant="ghost"
              >
                <MenuIcon />
              </Button>
              <nav aria-label="面包屑" className="flex min-w-0 flex-1 items-center gap-1.5">
                <span className="hidden text-muted-foreground @md:inline">{breadcrumb.root}</span>
                <ChevronRightIcon aria-hidden className="hidden size-3.5 text-muted-foreground/60 @md:inline" />
                <span aria-current="page" className="truncate font-medium">
                  {breadcrumb.title}
                </span>
              </nav>
              {onReRun && (
                <Button className="hidden @2xl:inline-flex" onClick={onReRun} size="sm" variant="ghost">
                  <RotateCwIcon />
                  重跑
                </Button>
              )}
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      aria-expanded={navOpen}
                      aria-label={navOpen ? "收起侧栏" : "展开侧栏"}
                      className="hidden @3xl:inline-flex"
                      onClick={() => setNavOpen((o) => !o)}
                      size="icon-sm"
                      variant={navOpen ? "ghost" : "secondary"}
                    />
                  }
                >
                  <PanelLeftIcon />
                </TooltipTrigger>
                <TooltipPopup>{navOpen ? "收起侧栏" : "展开侧栏"}</TooltipPopup>
              </Tooltip>
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      aria-expanded={showPanel}
                      aria-label={showPanel ? "收起工作面板" : "展开工作面板"}
                      onClick={togglePanel}
                      size="icon-sm"
                      variant={showPanel ? "secondary" : "ghost"}
                    />
                  }
                >
                  <PanelRightIcon />
                </TooltipTrigger>
                <TooltipPopup>{showPanel ? "收起工作面板" : "展开工作面板"}</TooltipPopup>
              </Tooltip>
            </header>
            <div className="min-h-0 flex-1">{children}</div>
          </main>

          {docked && (
            <AnimatePresence initial={false}>
              {panelOpen && (
                <motion.div
                  animate={{ width: w + 8, opacity: 1 }}
                  className="flex shrink-0"
                  exit={{ width: 0, opacity: 0 }}
                  initial={{ width: 0, opacity: 0 }}
                  transition={dragging ? { duration: 0 } : spring}
                >
                  <div
                    aria-controls={panelId}
                    aria-label="调整工作面板宽度"
                    aria-orientation="vertical"
                    aria-valuemax={maxW}
                    aria-valuemin={minPanelWidth}
                    aria-valuenow={Math.round(w)}
                    className="group/handle relative flex w-2 shrink-0 cursor-col-resize touch-none items-center justify-center outline-none before:absolute before:inset-y-0 before:-inset-x-2"
                    onDoubleClick={() => setWidth(clamp(defaultW))}
                    onKeyDown={onHandleKey}
                    onPointerCancel={onPointerUp}
                    onPointerDown={onPointerDown}
                    onPointerMove={onPointerMove}
                    onPointerUp={onPointerUp}
                    role="separator"
                    tabIndex={0}
                  >
                    <motion.span
                      animate={{ height: dragging ? 56 : 32 }}
                      className={cn(
                        "w-1 rounded-full bg-muted-foreground/24 transition-colors group-hover/handle:bg-muted-foreground/48 group-focus-visible/handle:bg-ring",
                        dragging && "bg-info!",
                      )}
                      transition={spring}
                    />
                  </div>
                  <section
                    aria-label="工作面板"
                    className={cn(
                      "relative flex min-w-0 flex-1 flex-col overflow-hidden rounded-2xl border-0 bg-card shadow-xs/5",
                      dragging && "pointer-events-none",
                    )}
                    id={panelId}
                    style={{ width: w }}
                  >
                    <WorkPanel
                      asksContent={asksContent}
                      asksLabel={asksLabel}
                      artifactsContent={artifactsContent}
                      onClose={() => setPanelOpen(false)}
                      onPanelTabChange={onPanelTabChange}
                      panelTab={panelTab}
                    />
                    <AnimatePresence>
                      {dragging && (
                        <motion.span
                          animate={{ opacity: 1, y: 0 }}
                          className="pointer-events-none absolute bottom-4 left-1/2 -translate-x-1/2 rounded-full bg-foreground px-2 py-0.5 font-mono text-[11px] text-background tabular-nums"
                          exit={{ opacity: 0, y: 4 }}
                          initial={{ opacity: 0, y: 4 }}
                        >
                          {Math.round(w)}px
                        </motion.span>
                      )}
                    </AnimatePresence>
                  </section>
                </motion.div>
              )}
            </AnimatePresence>
          )}
        </div>

        {!docked && (
          <AnimatePresence>
            {overlayOpen && (
              <>
                <motion.div
                  animate={{ opacity: 1 }}
                  aria-hidden
                  className="absolute inset-0 z-30 bg-black/24"
                  exit={{ opacity: 0 }}
                  initial={{ opacity: 0 }}
                  onClick={() => setOverlayOpen(false)}
                />
                <motion.section
                  animate={{ x: 0 }}
                  aria-label="工作面板"
                  className="absolute inset-y-2 right-2 z-30 flex w-[min(400px,calc(100%-1rem))] flex-col overflow-hidden rounded-2xl border-0 bg-card shadow-lg/10"
                  exit={{ x: "110%" }}
                  initial={{ x: "110%" }}
                  transition={spring}
                >
                  <WorkPanel
                    asksContent={asksContent}
                    asksLabel={asksLabel}
                    artifactsContent={artifactsContent}
                    onClose={() => setOverlayOpen(false)}
                    onPanelTabChange={onPanelTabChange}
                    panelTab={panelTab}
                  />
                </motion.section>
              </>
            )}
          </AnimatePresence>
        )}
      </div>
    </MotionConfig>
  );
}
