import { useEffect, useState } from 'react'
import { LogOut, RotateCcw, Save, Settings, ShieldAlert, Trash2 } from 'lucide-react'
import { toast } from 'sonner'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { useSetSystemPrompt, useSystemPrompt } from '@/hooks/use-credentials'
import { extractErrorMessage } from '@/lib/utils'
import type { CredentialManager } from '@/hooks/use-credential-manager'

interface SettingsPageProps {
  manager: CredentialManager
  onLogout: () => void
}

export function SettingsPage({ manager, onLogout }: SettingsPageProps) {
  const { data: systemPromptData, isLoading: isLoadingSystemPrompt } = useSystemPrompt()
  const { mutate: saveSystemPrompt, isPending: isSavingSystemPrompt } = useSetSystemPrompt()
  const [systemPromptDraft, setSystemPromptDraft] = useState('')

  useEffect(() => {
    if (systemPromptData?.defaultSystemPrompt !== undefined) {
      setSystemPromptDraft(systemPromptData.defaultSystemPrompt)
    }
  }, [systemPromptData?.defaultSystemPrompt])

  const handleSaveSystemPrompt = () => {
    saveSystemPrompt(systemPromptDraft, {
      onSuccess: (response) => {
        setSystemPromptDraft(response.defaultSystemPrompt)
        toast.success('默认系统提示词已保存')
      },
      onError: (error) => {
        toast.error(`保存失败: ${extractErrorMessage(error)}`)
      },
    })
  }

  const credentialCount = manager.data?.credentials.length || 0

  return (
    <div className="space-y-6">
      <div className="flex items-center gap-2">
        <Settings className="h-5 w-5 text-muted-foreground" />
        <h1 className="text-xl font-semibold">设置</h1>
      </div>

      {/* 默认系统提示词 */}
      <Card>
        <CardHeader>
          <CardTitle>默认系统提示词</CardTitle>
          <CardDescription>
            对所有模型生效的全局默认系统提示词（模型级映射在「计费」页单独配置）
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          <textarea
            value={systemPromptDraft}
            onChange={(e) => setSystemPromptDraft(e.target.value)}
            placeholder="Enter the global default system prompt"
            className="min-h-28 w-full resize-y rounded-md border border-input bg-background px-3 py-2 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
          />
          <div className="flex flex-wrap items-center gap-2">
            <Button
              onClick={handleSaveSystemPrompt}
              disabled={isLoadingSystemPrompt || isSavingSystemPrompt}
              size="sm"
            >
              <Save className="h-4 w-4" />
              {isSavingSystemPrompt ? '保存中...' : '保存提示词'}
            </Button>
            <Button
              variant="outline"
              onClick={() => setSystemPromptDraft(systemPromptData?.defaultSystemPrompt || '')}
              disabled={isLoadingSystemPrompt || isSavingSystemPrompt}
              size="sm"
            >
              <RotateCcw className="h-4 w-4" />
              恢复当前
            </Button>
          </div>
        </CardContent>
      </Card>

      {/* 批量并发上限 */}
      <Card>
        <CardHeader>
          <CardTitle>批量并发上限</CardTitle>
          <CardDescription>
            一次性设置全部凭据的最大并发数（单凭据可在「凭据」页单独编辑）
          </CardDescription>
        </CardHeader>
        <CardContent>
          <div className="flex flex-wrap items-center gap-2">
            <Input
              type="number"
              min="1"
              value={manager.bulkConcurrencyDraft}
              onChange={(e) => manager.setBulkConcurrencyDraft(e.target.value)}
              className="h-9 w-24"
              disabled={manager.isSettingBulkConcurrency}
              aria-label="批量并发上限"
            />
            <Button
              size="sm"
              variant="outline"
              onClick={manager.handleApplyBulkConcurrency}
              disabled={manager.isSettingBulkConcurrency || credentialCount === 0}
            >
              {manager.isSettingBulkConcurrency ? '应用中...' : '应用到全部凭据'}
            </Button>
            <span className="text-xs text-muted-foreground">共 {credentialCount} 个凭据</span>
          </div>
        </CardContent>
      </Card>

      {/* 危险操作 */}
      <Card className="border-destructive/50">
        <CardHeader>
          <CardTitle className="flex items-center gap-2 text-destructive">
            <ShieldAlert className="h-5 w-5" />
            危险操作
          </CardTitle>
          <CardDescription>以下操作无法撤销，请谨慎执行</CardDescription>
        </CardHeader>
        <CardContent className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-md border border-destructive/30 bg-destructive/5 px-4 py-3">
            <div>
              <p className="text-sm font-medium">清空全部凭据</p>
              <p className="text-xs text-muted-foreground">
                逐个禁用并删除当前全部 {credentialCount} 个凭据，服务将无可用凭据
              </p>
            </div>
            <Button
              variant="destructive"
              size="sm"
              onClick={manager.handleClearAllCredentials}
              disabled={credentialCount === 0}
            >
              <Trash2 className="h-4 w-4" />
              清空全部凭据
            </Button>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-3 rounded-md border px-4 py-3">
            <div>
              <p className="text-sm font-medium">登出</p>
              <p className="text-xs text-muted-foreground">清除本地保存的 Admin API Key 并返回登录页</p>
            </div>
            <Button variant="outline" size="sm" onClick={onLogout}>
              <LogOut className="h-4 w-4" />
              登出
            </Button>
          </div>
        </CardContent>
      </Card>
    </div>
  )
}
