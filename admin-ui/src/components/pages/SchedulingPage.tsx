import { Check, GitBranch, Loader2 } from 'lucide-react'
import { toast } from 'sonner'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { FreezeConfigPanel } from '@/components/freeze-config-panel'
import { useLoadBalancingMode, useSetLoadBalancingMode } from '@/hooks/use-credentials'
import { extractErrorMessage } from '@/lib/utils'
import type { LoadBalancingMode } from '@/types/api'

const MODE_OPTIONS: {
  value: LoadBalancingMode
  label: string
  description: string
  detail: string
}[] = [
  {
    value: 'priority',
    label: '优先级模式',
    description: '按优先级数字，越小越先',
    detail: '每次请求选择优先级数字最小的可用凭据。适合有明确主备关系的场景，可用「提高/降低优先级」按钮调整顺序。',
  },
  {
    value: 'balanced',
    label: '均衡模式',
    description: '按累计成功次数',
    detail: '每次请求选择累计成功次数最少的可用凭据，让请求在多个账号之间均匀分摊。',
  },
  {
    value: 'sub',
    label: '智能调度（按并发负载，推荐）',
    description: '按并发负载 + 限流规避',
    detail: '按每个账号当前的并发负载分配请求，并自动避开被限流或进入冷却的账号。高并发场景下更稳定。',
  },
]

export function SchedulingPage() {
  const { data, isLoading } = useLoadBalancingMode()
  const { mutate: setLoadBalancingMode, isPending } = useSetLoadBalancingMode()

  const currentMode: LoadBalancingMode = data?.mode || 'priority'

  const handleChange = (mode: LoadBalancingMode) => {
    if (mode === currentMode) return

    setLoadBalancingMode(mode, {
      onSuccess: () => {
        const option = MODE_OPTIONS.find((item) => item.value === mode)
        toast.success(`已切换到${option?.label || mode}`)
      },
      onError: (error) => {
        toast.error(`切换失败: ${extractErrorMessage(error)}`)
      },
    })
  }

  return (
    <div className="space-y-6">
      <div className="flex items-center gap-2">
        <GitBranch className="h-5 w-5 text-muted-foreground" />
        <h1 className="text-xl font-semibold">调度</h1>
      </div>

      <Card>
        <CardHeader>
          <CardTitle>负载均衡模式</CardTitle>
          <CardDescription>
            {isLoading ? '正在读取当前模式...' : `当前生效：${MODE_OPTIONS.find((m) => m.value === currentMode)?.label || currentMode}`}
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          {MODE_OPTIONS.map((option) => {
            const active = option.value === currentMode
            return (
              <button
                key={option.value}
                type="button"
                onClick={() => handleChange(option.value)}
                disabled={isLoading || isPending}
                className={`flex w-full items-start gap-3 rounded-lg border p-4 text-left transition-colors disabled:opacity-50 ${
                  active ? 'border-primary bg-primary/5' : 'border-input hover:bg-accent'
                }`}
              >
                <span className="mt-0.5 flex h-5 w-5 shrink-0 items-center justify-center">
                  {active && <Check className="h-4 w-4 text-primary" />}
                </span>
                <span className="min-w-0 flex-1">
                  <span className="flex flex-wrap items-center gap-2">
                    <span className="text-sm font-medium">{option.label}</span>
                    <span className="text-xs text-muted-foreground">{option.description}</span>
                    {active && (
                      <span className="rounded bg-green-100 px-1.5 py-0.5 text-xs text-green-700 dark:bg-green-900 dark:text-green-300">
                        当前生效
                      </span>
                    )}
                  </span>
                  <span className="mt-1 block text-xs text-muted-foreground">{option.detail}</span>
                </span>
                {isPending && (
                  <Loader2 className="mt-0.5 h-4 w-4 shrink-0 animate-spin text-muted-foreground" />
                )}
              </button>
            )
          })}
        </CardContent>
      </Card>

      <FreezeConfigPanel />
    </div>
  )
}
