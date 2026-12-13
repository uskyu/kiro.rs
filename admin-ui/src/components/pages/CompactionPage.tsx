import { useEffect, useState } from 'react'
import { AlertTriangle, Minimize2, RotateCcw, Save } from 'lucide-react'
import { toast } from 'sonner'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { useCompaction, useSetCompaction } from '@/hooks/use-credentials'
import { extractErrorMessage } from '@/lib/utils'
import type { CompactionConfigResponse, CompactionStrategy } from '@/types/api'

// 参考窗口：后端按实测可用上限估算（非 haiku 模型 550K，标称 1M 不可靠），
// 与实际压缩行为保持一致，避免界面数值误导。
const MODEL_WINDOW_TOKENS = 550_000

// 摘要模型可选项（不含 haiku：窗口仅 200K，压不了大对话）
const SUMMARY_MODELS: { value: string | null; label: string }[] = [
  { value: null, label: '跟随原模型（推荐）' },
  { value: 'claude-sonnet-5', label: 'claude-sonnet-5' },
  { value: 'claude-sonnet-5-5', label: 'claude-sonnet-5-5' },
  { value: 'claude-opus-5', label: 'claude-opus-5' },
  { value: 'claude-opus-5-5', label: 'claude-opus-5-5' },
]

const DEFAULT_CONFIG: CompactionConfigResponse = {
  enabled: false,
  triggerRatio: 0.75,
  targetRatio: 0.5,
  keepRecentMessages: 10,
  strategy: 'drop',
  summaryModel: null,
}

const STRATEGY_OPTIONS: {
  value: CompactionStrategy
  label: string
  description: string
}[] = [
  { value: 'drop', label: '丢弃中段 (drop)', description: '毫秒级，丢弃中段历史（最快）' },
  { value: 'summarize', label: '摘要 (summarize)', description: '约 5-10 秒（实测 sonnet-5），保留中段语义' },
]

/** token 数格式化为「X.X 万」 */
function formatWan(tokens: number): string {
  return (tokens / 10_000).toFixed(1)
}

export function CompactionPage() {
  const { data, isLoading, error } = useCompaction()
  const { mutate: saveCompaction, isPending: isSaving } = useSetCompaction()

  const [form, setForm] = useState<CompactionConfigResponse>(DEFAULT_CONFIG)

  useEffect(() => {
    if (data) {
      setForm({
        enabled: data.enabled,
        triggerRatio: data.triggerRatio,
        targetRatio: data.targetRatio,
        keepRecentMessages: data.keepRecentMessages,
        strategy: data.strategy,
        summaryModel: data.summaryModel ?? null,
      })
    }
  }, [data])

  const invalidRatio = form.targetRatio >= form.triggerRatio
  const invalidKeepRecent = !Number.isInteger(form.keepRecentMessages) || form.keepRecentMessages < 0
  const invalidTriggerRange = form.triggerRatio < 0.1 || form.triggerRatio > 1
  const invalidTargetRange = form.targetRatio < 0.1 || form.targetRatio > 1
  const canSave = !invalidRatio && !invalidKeepRecent && !invalidTriggerRange && !invalidTargetRange

  const triggerTokens = Math.round(form.triggerRatio * MODEL_WINDOW_TOKENS)
  const targetTokens = Math.round(form.targetRatio * MODEL_WINDOW_TOKENS)

  const updateField = <K extends keyof CompactionConfigResponse>(
    key: K,
    value: CompactionConfigResponse[K]
  ) => {
    setForm((prev) => ({ ...prev, [key]: value }))
  }

  const handleSave = () => {
    if (!canSave) return

    saveCompaction(form, {
      onSuccess: () => toast.success('上下文压缩配置已保存'),
      onError: (err) => toast.error(`保存失败: ${extractErrorMessage(err)}`),
    })
  }

  const handleRestore = () => {
    if (data) {
      setForm({
        enabled: data.enabled,
        triggerRatio: data.triggerRatio,
        targetRatio: data.targetRatio,
        keepRecentMessages: data.keepRecentMessages,
        strategy: data.strategy,
        summaryModel: data.summaryModel ?? null,
      })
    } else {
      setForm(DEFAULT_CONFIG)
    }
  }

  const handleResetDefaults = () => {
    setForm(DEFAULT_CONFIG)
  }

  if (isLoading) {
    return (
      <div className="space-y-6">
        <PageTitle />
        <Card>
          <CardContent className="py-8 text-center text-muted-foreground">加载中...</CardContent>
        </Card>
      </div>
    )
  }

  return (
    <div className="space-y-6">
      <PageTitle />

      {error && (
        <Card className="border-destructive/50">
          <CardContent className="flex items-center gap-2 py-4 text-sm text-destructive">
            <AlertTriangle className="h-4 w-4" />
            读取压缩配置失败：{extractErrorMessage(error)}（可继续编辑后保存）
          </CardContent>
        </Card>
      )}

      <Card>
        <CardHeader>
          <CardTitle>上下文压缩</CardTitle>
          <CardDescription>
            对话历史接近模型上下文窗口时自动压缩，避免请求因超限失败。
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-6">
          {/* 总开关 */}
          <div className="flex items-center justify-between rounded-md border bg-muted/30 px-4 py-3">
            <div>
              <p className="text-sm font-medium">启用上下文压缩</p>
              <p className="text-xs text-muted-foreground">
                关闭时完全保留原始历史，长对话可能因超出窗口而失败
              </p>
            </div>
            <Switch
              checked={form.enabled}
              onCheckedChange={(checked) => updateField('enabled', checked)}
              aria-label="启用上下文压缩"
            />
          </div>

          <div className={form.enabled ? 'space-y-6' : 'space-y-6 opacity-60'}>
            {/* 触发比例 */}
            <div className="space-y-2">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <label className="text-sm font-medium" htmlFor="triggerRatio">
                  触发阈值比例
                </label>
                <span className="font-mono text-sm text-muted-foreground">
                  {(form.triggerRatio * 100).toFixed(0)}%
                </span>
              </div>
              <input
                id="triggerRatio"
                type="range"
                min="10"
                max="100"
                step="1"
                value={Math.round(form.triggerRatio * 100)}
                onChange={(e) => updateField('triggerRatio', Number(e.target.value) / 100)}
                disabled={!form.enabled}
                className="h-2 w-full cursor-pointer appearance-none rounded-lg bg-gray-200 accent-blue-500 dark:bg-gray-700"
              />
              <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
                <Input
                  type="number"
                  min="10"
                  max="100"
                  value={Math.round(form.triggerRatio * 100)}
                  onChange={(e) => {
                    const percent = Number(e.target.value)
                    updateField('triggerRatio', Number.isNaN(percent) ? 0.1 : percent / 100)
                  }}
                  disabled={!form.enabled}
                  className="h-8 w-20"
                  aria-label="触发阈值比例（百分比）"
                />
                <span>% （范围 10~100）</span>
              </div>
            </div>

            {/* 目标比例 */}
            <div className="space-y-2">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <label className="text-sm font-medium" htmlFor="targetRatio">
                  压缩目标比例
                </label>
                <span className="font-mono text-sm text-muted-foreground">
                  {(form.targetRatio * 100).toFixed(0)}%
                </span>
              </div>
              <input
                id="targetRatio"
                type="range"
                min="10"
                max="100"
                step="1"
                value={Math.round(form.targetRatio * 100)}
                onChange={(e) => updateField('targetRatio', Number(e.target.value) / 100)}
                disabled={!form.enabled}
                className="h-2 w-full cursor-pointer appearance-none rounded-lg bg-gray-200 accent-green-500 dark:bg-gray-700"
              />
              <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
                <Input
                  type="number"
                  min="10"
                  max="100"
                  value={Math.round(form.targetRatio * 100)}
                  onChange={(e) => {
                    const percent = Number(e.target.value)
                    updateField('targetRatio', Number.isNaN(percent) ? 0.1 : percent / 100)
                  }}
                  disabled={!form.enabled}
                  className="h-8 w-20"
                  aria-label="压缩目标比例（百分比）"
                />
                <span>% （必须小于触发阈值）</span>
              </div>
            </div>

            {/* 换算提示 */}
            <div className="rounded-md border bg-muted/30 px-4 py-3 text-sm">
              当前模型窗口 {formatWan(MODEL_WINDOW_TOKENS)} 万 token（按实测可用上限估算），达到{' '}
              <span className="font-mono font-medium text-blue-600">{formatWan(triggerTokens)} 万</span>{' '}
              token 时压缩，压到{' '}
              <span className="font-mono font-medium text-green-600">{formatWan(targetTokens)} 万</span>{' '}
              token
            </div>

            {/* 校验提示 */}
            {invalidRatio && (
              <div className="flex items-center gap-2 rounded-md border border-destructive/50 bg-destructive/5 px-4 py-3 text-sm text-destructive">
                <AlertTriangle className="h-4 w-4 shrink-0" />
                压缩目标比例必须小于触发阈值比例，否则压缩后会立刻再次触发
              </div>
            )}
            {(invalidTriggerRange || invalidTargetRange) && (
              <div className="flex items-center gap-2 rounded-md border border-destructive/50 bg-destructive/5 px-4 py-3 text-sm text-destructive">
                <AlertTriangle className="h-4 w-4 shrink-0" />
                两个比例都必须在 10% ~ 100% 之间
              </div>
            )}

            {/* 保留最近消息条数 */}
            <div className="space-y-2">
              <label className="text-sm font-medium" htmlFor="keepRecentMessages">
                保留最近消息条数
              </label>
              <div className="flex flex-wrap items-center gap-2">
                <Input
                  id="keepRecentMessages"
                  type="number"
                  min="0"
                  max="200"
                  value={form.keepRecentMessages}
                  onChange={(e) => updateField('keepRecentMessages', parseInt(e.target.value, 10) || 0)}
                  disabled={!form.enabled}
                  className="w-24"
                />
                <span className="text-xs text-muted-foreground">
                  压缩后原样保留最近 N 条消息（0~200），更早的历史按策略处理
                </span>
              </div>
              {invalidKeepRecent && (
                <p className="text-xs text-destructive">保留条数必须是 0~200 的整数</p>
              )}
            </div>

            {/* 压缩策略 */}
            <div className="space-y-2">
              <p className="text-sm font-medium">压缩策略</p>
              <div className="grid gap-2 sm:grid-cols-2">
                {STRATEGY_OPTIONS.map((option) => {
                  const active = option.value === form.strategy
                  return (
                    <button
                      key={option.value}
                      type="button"
                      onClick={() => updateField('strategy', option.value)}
                      disabled={!form.enabled}
                      className={`rounded-lg border px-4 py-3 text-left transition-colors ${
                        active ? 'border-primary bg-primary/5' : 'border-input hover:bg-accent'
                      }`}
                    >
                      <span className="block text-sm font-medium">{option.label}</span>
                      <span className="mt-0.5 block text-xs text-muted-foreground">
                        {option.description}
                      </span>
                    </button>
                  )
                })}
              </div>
            </div>

            {/* 摘要模型 */}
            <div className="space-y-2">
              <label className="text-sm font-medium" htmlFor="summaryModel">
                摘要模型
              </label>
              <select
                id="summaryModel"
                value={form.summaryModel ?? ''}
                onChange={(e) => updateField('summaryModel', e.target.value === '' ? null : e.target.value)}
                disabled={!form.enabled}
                className="flex h-10 w-full max-w-sm rounded-md border border-input bg-background px-3 py-2 text-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50"
              >
                {SUMMARY_MODELS.map((option) => (
                  <option key={option.value ?? 'follow'} value={option.value ?? ''}>
                    {option.label}
                  </option>
                ))}
              </select>
              <p className="text-xs text-muted-foreground">
                {form.strategy === 'summarize'
                  ? '用于生成历史摘要的模型。仅列出大窗口模型（haiku 仅 200K，压不了大对话）。'
                  : '仅「摘要」策略会调用摘要模型；「丢弃」策略不消耗额外调用。'}
              </p>
            </div>
          </div>

          {/* 操作按钮 */}
          <div className="flex flex-wrap items-center gap-2 border-t pt-4">
            <Button onClick={handleSave} disabled={!canSave || isSaving} size="sm">
              <Save className="h-4 w-4" />
              {isSaving ? '保存中...' : '保存配置'}
            </Button>
            <Button variant="outline" onClick={handleRestore} disabled={isSaving} size="sm">
              <RotateCcw className="h-4 w-4" />
              恢复已保存
            </Button>
            <Button variant="outline" onClick={handleResetDefaults} disabled={isSaving} size="sm">
              恢复默认值
            </Button>
            {!canSave && (
              <span className="text-xs text-destructive">存在校验错误，无法保存</span>
            )}
          </div>
        </CardContent>
      </Card>
    </div>
  )
}

function PageTitle() {
  return (
    <div className="flex items-center gap-2">
      <Minimize2 className="h-5 w-5 text-muted-foreground" />
      <h1 className="text-xl font-semibold">压缩</h1>
    </div>
  )
}
