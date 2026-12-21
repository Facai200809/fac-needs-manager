//! LLM 配置页：provider / model 双表管理（卡片流版式）
//!
//! 版式（按设计稿）：Provider 卡片横排（点击选中、右上 "+" 弹模态新增），
//! 下方 Models 分隔栏带 "+"，ModelCard 横排（默认高亮）。
//! 要点：
//! - 所有删除走 AlertDialog 二次确认；所有编辑/新增走模态框表单
//! - apiKey 只写不读：出参仅 apiKeySet 脱敏布尔；编辑时留空 = 保持不变
//! - provider 表单内置"可用模型探测"：探测结果多选后随表单保存批量入模型列表
//! - isDefault 互斥由后端保证（置真时清零其他默认），前端只透传布尔

import { useEffect, useState } from 'react'
import { Plus } from 'lucide-react'
import { api } from '@/api'
import { ConfirmDelete } from '@/components/ConfirmDeleteDialog'
import FullPage from '@/components/FullPage'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Checkbox } from '@/components/ui/checkbox'
import { ModelForm } from '@/components/ModelForm'
import {
  ADAPTERS_NEED_BASE_URL,
  type LlmAdapter,
  type LlmModelOut,
  type LlmProviderOut,
  type ProbeModelsOut,
} from '@/types'

/** genai 预设适配器全集（与 shared/schema/api.rs LlmAdapter::ALL 顺序一致） */
const ADAPTERS: { value: LlmAdapter; label: string }[] = [
  { value: 'openai', label: '通用 OpenAI 兼容' },
  { value: 'anthropic', label: '通用 Anthropic 兼容' },
  { value: 'ollama', label: 'Ollama（本地）' },
  { value: 'deepseek', label: 'DeepSeek' },
  { value: 'zai', label: '智谱 · Coding Plan' },
  { value: 'bigmodel', label: '智谱 · API' },
  { value: 'gemini', label: 'Google Gemini' },
  { value: 'openai_resp', label: 'OpenAI Responses API' },
  { value: 'moonshot', label: 'Moonshot AI' },
  { value: 'aliyun', label: '阿里云百炼' },
  { value: 'baidu', label: '百度千帆' },
  { value: 'xai', label: 'xAI' },
  { value: 'groq', label: 'Groq' },
  { value: 'fireworks', label: 'Fireworks' },
  { value: 'together', label: 'Together AI' },
  { value: 'cohere', label: 'Cohere' },
  { value: 'minimax', label: 'MiniMax' },
  { value: 'aihubmix', label: 'AIHubMix' },
  { value: 'mimo', label: 'Mimo' },
  { value: 'nebius', label: 'Nebius' },
  { value: 'ollama_cloud', label: 'Ollama Cloud' },
  { value: 'open_router', label: 'OpenRouter' },
  { value: 'vertex', label: 'Google Vertex AI' },
  { value: 'github_copilot', label: 'GitHub Copilot' },
  { value: 'opencode_go', label: 'OpenCode Go' },
  { value: 'bedrock_api', label: 'AWS Bedrock API' },
]

/** 通用协议适配器才要求 base_url（其余预设走 genai 默认 endpoint） */
const needsBaseUrl = (a: LlmAdapter) => ADAPTERS_NEED_BASE_URL.includes(a)

export default function LlmPage() {
  const [providers, setProviders] = useState<LlmProviderOut[]>([])
  const [models, setModels] = useState<LlmModelOut[]>([])
  /** 选中的 provider 逻辑名（决定 Models 区展示哪组卡片） */
  const [selected, setSelected] = useState<string | null>(null)
  /** provider 模态框：create / edit(name) */
  const [provDialog, setProvDialog] = useState<
    { mode: 'create' } | { mode: 'edit'; provider: LlmProviderOut } | null
  >(null)
  /** model 模态框：create（挂在选中 provider 下）/ edit(model) */
  const [modelDialog, setModelDialog] = useState<
    { mode: 'create' } | { mode: 'edit'; model: LlmModelOut } | null
  >(null)

  async function refresh(keepSelection = true) {
    const [ps, ms] = await Promise.all([
      api.listProviders().catch(() => null),
      api.listModels().catch(() => null),
    ])
    if (ps) setProviders(ps)
    if (ms) setModels(ms)
    if (!keepSelection) {
      setSelected(null)
      return
    }
    // 选中项被删后回退到首个 provider
    setSelected((cur) => (cur && ps?.some((p) => p.name === cur) ? cur : (ps?.[0]?.name ?? null)))
  }

  useEffect(() => {
    void refresh(false)
  }, [])

  const selectedProvider = providers.find((p) => p.name === selected) ?? null
  const selectedModels = models.filter((m) => m.provider === selected)

  return (
    <FullPage>
      <div className="h-full w-full overflow-y-auto px-6 py-8">
        {/* 页题 + 新增 provider */}
        <div className="flex items-start justify-between">
          <div>
            <h2 className="font-heading text-xl font-bold">LLM 配置</h2>
            <p className="mt-1 text-sm text-muted-foreground">
              点选 provider 卡片查看其模型；api-key 只写不读（编辑留空 = 保持不变）。
            </p>
          </div>
          <Button
            size="icon"
            variant="outline"
            aria-label="新增 Provider"
            onClick={() => setProvDialog({ mode: 'create' })}
          >
            <Plus />
          </Button>
        </div>

        {/* ── Provider 卡片行 ── */}
        <ProviderRow
          providers={providers}
          models={models}
          selected={selected}
          onSelect={setSelected}
          onEdit={(p) => setProvDialog({ mode: 'edit', provider: p })}
          onDeleted={() => void refresh()}
          onCreate={() => setProvDialog({ mode: 'create' })}
        />

        {/* ── Models 分隔栏 ── */}
        <div className="mt-10 flex items-center gap-3">
          <span className="h-px flex-1 bg-border" />
          <h3 className="font-heading text-base font-bold">
            Models{selectedProvider ? ` · ${selectedProvider.name}` : ''}
            {selectedProvider ? ` · ${selectedModels.length} 个` : ''}
          </h3>
          <span className="h-px flex-1 bg-border" />
          <Button
            size="icon"
            variant="outline"
            aria-label="新增 Model"
            disabled={!selectedProvider}
            onClick={() => setModelDialog({ mode: 'create' })}
          >
            <Plus />
          </Button>
        </div>

        {/* ── Model 卡片行 ── */}
        <div className="mt-4 grid grid-cols-[repeat(auto-fill,minmax(280px,1fr))] gap-4">
          {!selectedProvider && (
            <p className="text-sm text-muted-foreground">先在上方选择一个 provider</p>
          )}
          {selectedProvider && selectedModels.length === 0 && (
            <p className="text-sm text-muted-foreground">
              该 provider 还没有模型，点右侧 + 登记，或在 provider 编辑里探测添加
            </p>
          )}
          {selectedModels.map((m) => (
            <ModelCard
              key={m.id}
              model={m}
              onChanged={() => void refresh()}
              onEdit={() => setModelDialog({ mode: 'edit', model: m })}
            />
          ))}
        </div>

        {/* ── 模态框 ── */}
        {provDialog && (
          <ProviderDialog
            mode={provDialog.mode}
            provider={provDialog.mode === 'edit' ? provDialog.provider : null}
            existingModels={models}
            onClose={() => setProvDialog(null)}
            onSaved={() => {
              setProvDialog(null)
              void refresh()
            }}
          />
        )}
        {modelDialog && (
          <ModelDialog
            mode={modelDialog.mode}
            model={modelDialog.mode === 'edit' ? modelDialog.model : null}
            defaultProvider={selected ?? undefined}
            providers={providers}
            onClose={() => setModelDialog(null)}
            onSaved={() => {
              setModelDialog(null)
              void refresh()
            }}
          />
        )}
      </div>
    </FullPage>
  )
}

// ── Provider 卡片行 ──

/** Provider 卡片网格：选中高亮；空态引导；自动换行铺满宽度 */
function ProviderRow({
  providers,
  models,
  selected,
  onSelect,
  onEdit,
  onDeleted,
  onCreate,
}: {
  providers: LlmProviderOut[]
  models: LlmModelOut[]
  selected: string | null
  onSelect(name: string): void
  onEdit(p: LlmProviderOut): void
  onDeleted(): void
  onCreate(): void
}) {
  return (
    <section className="relative mt-6">
      <div className="grid grid-cols-[repeat(auto-fill,minmax(280px,1fr))] gap-4">
        {providers.length === 0 && (
          <button
            type="button"
            onClick={onCreate}
            className="flex h-36 w-full items-center justify-center rounded-xl border border-dashed text-sm text-muted-foreground hover:bg-muted/40"
          >
            还没有 Provider，点此登记第一个
          </button>
        )}
        {providers.map((p) => {
          const ms = models.filter((m) => m.provider === p.name)
          const isSel = p.name === selected
          return (
            <Card
              key={p.id}
              onClick={() => onSelect(p.name)}
              className={
                'cursor-pointer p-5 transition-shadow' +
                (isSel ? ' shadow-md ring-2 ring-primary' : ' hover:shadow-sm')
              }
            >
              <div className="flex items-start justify-between gap-2">
                <div className="min-w-0">
                  <p className="truncate font-medium">{p.name}</p>
                  <div className="mt-1.5 flex flex-wrap gap-1">
                    <Badge variant="outline" className="font-mono text-[10px]">
                      {p.adapter}
                    </Badge>
                    {p.apiKeySet && (
                      <Badge variant="success" className="text-[10px]">
                        key
                      </Badge>
                    )}
                  </div>
                </div>
                {isSel && <Badge variant="info">选中</Badge>}
              </div>
              {/* 模型 tag：前 2 个 + "+N" */}
              <div className="mt-2.5 flex flex-wrap gap-1 text-xs text-muted-foreground">
                {ms.slice(0, 2).map((m) => (
                  <span key={m.id} className="rounded bg-muted px-1.5 py-0.5 font-mono text-[10px]">
                    {m.name}
                    {m.isDefault ? ' ·默认' : ''}
                  </span>
                ))}
                {ms.length > 2 && (
                  <span className="rounded bg-muted px-1.5 py-0.5 text-[10px]">
                    +{ms.length - 2}
                  </span>
                )}
                {ms.length === 0 && <span className="text-[10px]">无模型</span>}
              </div>
              <div className="mt-3 flex justify-end gap-1">
                <Button size="xs" variant="ghost" onClick={() => onEdit(p)}>
                  编辑
                </Button>
                <ConfirmDelete label={`删除 provider ${p.name}（级联删除其模型）`} onDelete={() => api.deleteProvider(p.name).then(onDeleted)} />
              </div>
            </Card>
          )
        })}
      </div>
    </section>
  )
}

// ── Model 卡片 ──

/** Model 卡片：默认高亮（ring）；操作：设为默认 / 编辑 / 删除 */
function ModelCard({
  model,
  onChanged,
  onEdit,
}: {
  model: LlmModelOut
  onChanged(): void
  onEdit(): void
}) {
  return (
    <Card
      className={'p-5' + (model.isDefault ? ' ring-2 ring-primary' : '')}
    >
      <div className="flex items-center justify-between gap-2">
        <p className="truncate font-mono text-sm font-medium">{model.name}</p>
        {model.isDefault && <Badge variant="info">默认</Badge>}
      </div>
      <p className="mt-1 text-xs text-muted-foreground">{model.provider}</p>
      <div className="mt-3 flex justify-end gap-1">
        {!model.isDefault && (
          <Button
            size="xs"
            variant="ghost"
            onClick={() =>
              api
                .updateModel(model.name, {
                  name: model.name,
                  provider: model.provider,
                  isDefault: true,
                })
                .then(onChanged)
                .catch((e) => alert(`设默认失败: ${e}`))
            }
          >
            设为默认
          </Button>
        )}
        <Button size="xs" variant="ghost" onClick={onEdit}>
          编辑
        </Button>
        <ConfirmDelete label={`删除 model ${model.name}`} onDelete={() => api.deleteModel(model.name).then(onChanged)} />
      </div>
    </Card>
  )
}

// ── Provider 模态框（新增 / 编辑 + 模型探测） ──

function ProviderDialog({
  mode,
  provider,
  existingModels,
  onClose,
  onSaved,
}: {
  mode: 'create' | 'edit'
  provider: LlmProviderOut | null
  existingModels: LlmModelOut[]
  onClose(): void
  onSaved(): void
}) {
  const isEdit = mode === 'edit'
  const [name, setName] = useState(provider?.name ?? '')
  const [adapter, setAdapter] = useState<LlmAdapter>(
    (provider?.adapter as LlmAdapter) ?? 'openai',
  )
  const [baseUrl, setBaseUrl] = useState(provider?.baseUrl ?? '')
  const [apiKey, setApiKey] = useState('')
  const [apiKeyEnv, setApiKeyEnv] = useState('')

  // ── 探测状态 ──
  const [probing, setProbing] = useState(false)
  const [probeError, setProbeError] = useState<string | null>(null)
  const [probeResult, setProbeResult] = useState<ProbeModelsOut | null>(null)
  const [staged, setStaged] = useState<Set<string>>(new Set())
  /** 该 provider 已登记的模型名（探测列表里剔除，避免重复添加） */
  const existingNames = new Set(
    existingModels.filter((m) => m.provider === (isEdit ? provider?.name : name)).map((m) => m.name),
  )

  const bothFilled = apiKey.trim() !== '' && apiKeyEnv.trim() !== ''
  const requireUrl = needsBaseUrl(adapter)
  /** 探测可用性：key 不能双填、URL 规则满足；编辑模式可回退库内 key，新增模式需已填 key 或 env */
  const canProbe =
    !bothFilled &&
    (!requireUrl || baseUrl.trim() !== '') &&
    (isEdit || apiKey.trim() !== '' || apiKeyEnv.trim() !== '')

  async function handleProbe() {
    setProbing(true)
    setProbeError(null)
    try {
      const out = await api.probeModels({
        adapter,
        baseUrl: baseUrl.trim(),
        ...(apiKeyEnv.trim() ? { apiKeyEnv: apiKeyEnv.trim() } : apiKey.trim() ? { apiKey: apiKey.trim() } : {}),
        ...(isEdit && provider ? { provider: provider.name } : {}),
      })
      setProbeResult(out)
      setStaged(new Set())
    } catch (e) {
      setProbeResult(null)
      setProbeError(e instanceof Error ? e.message : String(e))
    } finally {
      setProbing(false)
    }
  }

  async function handleSave() {
    if (!isEdit && !name.trim()) throw new Error('name 不能为空')
    if (requireUrl && !baseUrl.trim()) {
      throw new Error('该适配器为通用协议适配器，必须填写 Base URL')
    }
    // key 语义：留空 = 保持不变（编辑）；env 优先
    const keyPart = apiKeyEnv.trim()
      ? { apiKeyEnv: apiKeyEnv.trim() }
      : apiKey.trim()
        ? { apiKey: apiKey.trim() }
        : {}
    if (isEdit && provider) {
      await api.updateProvider(provider.name, { adapter, baseUrl: baseUrl.trim(), ...keyPart })
    } else {
      await api.createProvider({ name: name.trim(), adapter, baseUrl: baseUrl.trim(), ...keyPart })
    }
    // 探测选中的模型批量入列表（409 重名跳过）
    const target = isEdit && provider ? provider.name : name.trim()
    for (const modelName of staged) {
      await api.createModel({ name: modelName, provider: target }).catch(() => null)
    }
    onSaved()
  }

  return (
    <ModelForm
      open
      maxWidth="max-w-xl"
      onOpenChange={(o) => !o && onClose()}
      submitLabel={isEdit ? '保存' : `登记${staged.size > 0 ? `（含 ${staged.size} 个模型）` : ''}`}
      title={isEdit ? `编辑 Provider · ${provider?.name}` : '登记 Provider'}
      onSubmit={handleSave}
      fields={[
        {
          key: 'provider-name',
          type: 'text',
          label: '名称',
          colSpan: 1,
          value: name,
          onChange: setName,
          disabled: isEdit,
        },
        {
          key: 'provider-adapter',
          type: 'select',
          label: '适配器',
          colSpan: 1,
          value: adapter,
          onChange: (v) => setAdapter((v as LlmAdapter) ?? 'openai'),
          options: ADAPTERS,
        },
        {
          key: 'provider-url',
          type: 'text',
          label: `Base URL${requireUrl ? '（必填）' : '（可选）'}`,
          colSpan: 1,
          mono: true,
          placeholder: requireUrl ? 'https://api.example.com/v1' : '留空走预设默认 endpoint',
          value: baseUrl,
          onChange: setBaseUrl,
        },
        {
          key: 'provider-env',
          type: 'text',
          label: `API Key 环境变量名${apiKey.trim() !== '' ? '（二选一）' : ''}`,
          colSpan: 1,
          mono: true,
          placeholder: 'MY_API_KEY',
          autoComplete: 'off',
          value: apiKeyEnv,
          onChange: setApiKeyEnv,
        },
        {
          key: 'provider-key',
          type: 'password',
          label: `API Key${isEdit ? '（留空保持不变）' : apiKeyEnv.trim() !== '' ? '（与 env 二选一）' : ''}`,
          colSpan: 2,
          autoComplete: 'new-password',
          value: apiKey,
          onChange: setApiKey,
        },
        {
          key: 'provider-probe',
          type: 'custom',
          render: () => (
            <div className="rounded-lg border bg-muted/30 p-3">
              <div className="flex items-center justify-between gap-2">
                <p className="text-sm font-medium">可用模型探测</p>
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  loading={probing}
                  disabled={!canProbe}
                  onClick={() => void handleProbe()}
                >
                  探测
                </Button>
              </div>
              {!canProbe && !probing && (
                <p className="mt-1.5 text-xs text-muted-foreground">
                  {bothFilled
                    ? 'API Key 与环境变量名只能填一个'
                    : isEdit
                      ? '填好适配器即可探测（key 用已登记的）'
                      : '先填 API Key（或环境变量名）后可探测'}
                </p>
              )}
              {probeError && <p className="mt-1.5 text-xs text-destructive">{probeError}</p>}
              {probeResult && (
                <div className="mt-2">
                  {probeResult.models.length === 0 ? (
                    <p className="text-xs text-muted-foreground">接口连通，但未返回任何模型</p>
                  ) : (
                    <>
                      <div className="max-h-44 overflow-y-auto rounded border bg-background p-1.5">
                        {probeResult.models.map((m) => {
                          const exists = existingNames.has(m)
                          return (
                            <label
                              key={m}
                              className={
                                'flex cursor-pointer items-center gap-2 rounded px-2 py-1 font-mono text-xs hover:bg-muted/60' +
                                (exists ? ' opacity-50' : '')
                              }
                            >
                              <Checkbox
                                checked={staged.has(m)}
                                disabled={exists}
                                onCheckedChange={(c) => {
                                  const next = new Set(staged)
                                  if (c === true) next.add(m)
                                  else next.delete(m)
                                  setStaged(next)
                                }}
                              />
                              <span className="truncate">{m}</span>
                              {exists && <span className="ms-auto text-[10px]">已添加</span>}
                            </label>
                          )
                        })}
                      </div>
                      <p className="mt-1.5 text-xs text-muted-foreground">
                        已选 {staged.size} 个，保存后自动加入该 provider 的模型列表
                      </p>
                    </>
                  )}
                </div>
              )}
            </div>
          ),
        },
      ]}
    />
  )
}

// ── Model 模态框（新增 / 编辑） ──

function ModelDialog({
  mode,
  model,
  defaultProvider,
  providers,
  onClose,
  onSaved,
}: {
  mode: 'create' | 'edit'
  model: LlmModelOut | null
  defaultProvider?: string
  providers: LlmProviderOut[]
  onClose(): void
  onSaved(): void
}) {
  const isEdit = mode === 'edit'
  const [name, setName] = useState(model?.name ?? '')
  const [provider, setProvider] = useState(model?.provider ?? defaultProvider ?? '')
  const [isDefault, setIsDefault] = useState(model?.isDefault ?? false)

  async function handleSave() {
    if (isEdit && model) {
      await api.updateModel(model.name, {
        name: name.trim(),
        provider,
        ...(isDefault ? { isDefault: true } : {}),
      })
    } else {
      await api.createModel({
        name: name.trim(),
        provider,
        ...(isDefault ? { isDefault: true } : {}),
      })
    }
    onSaved()
  }

  return (
    <ModelForm
      open
      maxWidth="max-w-md"
      onOpenChange={(o) => !o && onClose()}
      submitDisabled={!provider}
      submitLabel={isEdit ? '保存' : '登记'}
      title={isEdit ? `编辑 Model · ${model?.name}` : '登记 Model'}
      onSubmit={handleSave}
      fields={[
        {
          key: 'model-name',
          type: 'text',
          label: '名称',
          mono: true,
          placeholder: 'glm-4.6 / zai_coding::glm-4.6',
          value: name,
          onChange: setName,
        },
        {
          key: 'model-provider',
          type: 'select',
          label: 'Provider',
          value: provider || null,
          onChange: (v) => setProvider(v ?? ''),
          options: providers.map((p) => ({ value: p.name, label: p.name })),
          emptyHint: '请先登记 provider',
        },
        {
          key: 'model-default',
          type: 'checkbox',
          label: '设为默认（全局唯一，后端互斥）',
          checked: isDefault,
          onCheckedChange: setIsDefault,
        },
      ]}
    />
  )
}
