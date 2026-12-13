import { Check, Gauge, LayoutDashboard } from 'lucide-react'
import { toast } from 'sonner'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Badge } from '@/components/ui/badge'
import { Input } from '@/components/ui/input'
import {
  useLoadBalancingMode,
  useSetLoadBalancingMode,
  useStats,
} from '@/hooks/use-credentials'
import { extractErrorMessage } from '@/lib/utils'
import type { CredentialManager } from '@/hooks/use-credential-manager'
import type { LoadBalancingMode } from '@/types/api'

// 负载均衡模式选项
const LOAD_BALANCING_MODES: {
  value: LoadBalancingMode
  label: string
  buttonLabel: string
  description: string
}[] = [
  { value: 'priority', label: '优先级', buttonLabel: '优先级模式', description: '按优先级数字，越小越先' },
  { value: 'balanced', label: '均衡', buttonLabel: '均衡模式', description: '按累计成功次数' },
  {
    value: 'sub',
    label: '智能调度（按并发负载，推荐）',
    buttonLabel: '智能调度',
    description: '按每个账号的并发负载分配请求，并自动避开被限流的账号',
  },
]

interface OverviewPageProps {
  manager: CredentialManager
}

export function OverviewPage({ manager }: OverviewPageProps) {
  const { data } = manager

  const { data: stats } = useStats()
  const { data: loadBalancingData, isLoading: isLoadingMode } = useLoadBalancingMode()
  const { mutate: setLoadBalancingMode, isPending: isSettingMode } = useSetLoadBalancingMode()

  const currentMode: LoadBalancingMode = loadBalancingData?.mode || 'priority'

  const handleChangeLoadBalancing = (mode: LoadBalancingMode) => {
    if (mode === currentMode) return

    setLoadBalancingMode(mode, {
      onSuccess: () => {
        const option = LOAD_BALANCING_MODES.find((item) => item.value === mode)
        toast.success(`已切换到${option?.buttonLabel || mode}`)
      },
      onError: (error) => {
        toast.error(`切换失败: ${extractErrorMessage(error)}`)
      },
    })
  }

  return (
    <div className="space-y-6">
      <div className="flex items-center gap-2">
        <LayoutDashboard className="h-5 w-5 text-muted-foreground" />
        <h1 className="text-xl font-semibold">总览</h1>
      </div>

      {/* 统计卡片 */}
      <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
        <Card>
          <CardHeader className="pb-2">
            <CardTitle className="text-sm font-medium text-muted-foreground">凭据总数</CardTitle>
          </CardHeader>
          <CardContent>
            <div className="text-2xl font-bold">{data?.total || 0}</div>
            <p className="mt-1 text-xs text-muted-foreground">
              已禁用 {manager.disabledCredentialCount} 个
            </p>
          </CardContent>
        </Card>
        <Card>
          <CardHeader className="pb-2">
            <CardTitle className="text-sm font-medium text-muted-foreground">可用凭据</CardTitle>
          </CardHeader>
          <CardContent>
            <div className="text-2xl font-bold text-green-600">{data?.available || 0}</div>
            <p className="mt-1 text-xs text-muted-foreground">
              共 {data?.credentials.length || 0} 个凭据记录
            </p>
          </CardContent>
        </Card>
        <Card>
          <CardHeader className="pb-2">
            <CardTitle className="text-sm font-medium text-muted-foreground">并发请求</CardTitle>
          </CardHeader>
          <CardContent>
            <div className="text-2xl font-bold flex items-center gap-2">
              <span className="text-blue-600">{stats?.active_requests ?? '-'}</span>
              <span className="text-sm font-normal text-muted-foreground">
                / 累计 {stats?.total_requests?.toLocaleString() ?? '-'}
              </span>
            </div>
            <p className="mt-1 text-xs text-muted-foreground">每 3 秒自动刷新</p>
          </CardContent>
        </Card>
        <Card>
          <CardHeader className="pb-2">
            <CardTitle className="text-sm font-medium text-muted-foreground">当前活跃</CardTitle>
          </CardHeader>
          <CardContent>
            <div className="text-2xl font-bold flex items-center gap-2">
              #{data?.currentId || '-'}
              <Badge variant="success">活跃</Badge>
            </div>
            <p className="mt-1 text-xs text-muted-foreground">
              冷冻中 {data?.credentials.filter((c) => c.freezeRemainingSecs > 0).length || 0} 个
            </p>
          </CardContent>
        </Card>
      </div>

      {/* 负载均衡模式切换 */}
      <Card>
        <CardHeader className="pb-3">
          <CardTitle className="text-sm font-medium text-muted-foreground">
            负载均衡模式
          </CardTitle>
        </CardHeader>
        <CardContent>
          <div className="grid gap-2 md:grid-cols-3">
            {LOAD_BALANCING_MODES.map((option) => {
              const active = option.value === currentMode
              return (
                <button
                  key={option.value}
                  type="button"
                  onClick={() => handleChangeLoadBalancing(option.value)}
                  disabled={isLoadingMode || isSettingMode}
                  className={`flex flex-col items-start gap-1 rounded-md border px-3 py-2 text-left transition-colors disabled:opacity-50 ${
                    active
                      ? 'border-primary bg-primary/5'
                      : 'border-input hover:bg-accent'
                  }`}
                >
                  <span className="flex items-center gap-1.5 text-sm font-medium">
                    {active && <Check className="h-4 w-4 text-primary" />}
                    {option.label}
                  </span>
                  <span className="text-xs text-muted-foreground">{option.description}</span>
                </button>
              )
            })}
          </div>
          {isLoadingMode && (
            <p className="mt-2 text-xs text-muted-foreground">正在读取当前模式...</p>
          )}
        </CardContent>
      </Card>

      {/* 批量并发工具栏 */}
      {data?.credentials && data.credentials.length > 0 && (
        <Card>
          <CardHeader className="pb-3">
            <CardTitle className="text-sm font-medium text-muted-foreground">
              批量并发设置
            </CardTitle>
          </CardHeader>
          <CardContent>
            <div className="flex flex-wrap items-center gap-2 rounded-md border bg-muted/30 px-3 py-2">
              <Gauge className="h-4 w-4 text-muted-foreground" />
              <span className="text-sm text-muted-foreground">设置并发上限</span>
              <Input
                type="number"
                min="1"
                value={manager.bulkConcurrencyDraft}
                onChange={(e) => manager.setBulkConcurrencyDraft(e.target.value)}
                className="h-8 w-20"
                disabled={manager.isSettingBulkConcurrency}
              />
              <Button
                size="sm"
                variant="outline"
                onClick={manager.handleApplyBulkConcurrency}
                disabled={manager.isSettingBulkConcurrency}
              >
                {manager.isSettingBulkConcurrency ? '应用中...' : '应用到全部凭据'}
              </Button>
              <span className="text-xs text-muted-foreground">
                共 {data.credentials.length} 个凭据
              </span>
            </div>
          </CardContent>
        </Card>
      )}
    </div>
  )
}
