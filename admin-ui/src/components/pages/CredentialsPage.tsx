import {
  CheckCircle2,
  FileUp,
  KeyRound,
  Plus,
  RefreshCw,
  RotateCcw,
  Save,
  Trash2,
  Upload,
} from 'lucide-react'
import { Card, CardContent } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Badge } from '@/components/ui/badge'
import { CredentialCard } from '@/components/credential-card'
import type { CredentialManager } from '@/hooks/use-credential-manager'

interface CredentialsPageProps {
  manager: CredentialManager
}

export function CredentialsPage({ manager }: CredentialsPageProps) {
  const {
    data,
    currentCredentials,
    selectedIds,
    deselectAll,
    toggleSelect,
    handleViewBalance,
    handleEditCredential,
    balanceMap,
    loadingBalanceIds,
  } = manager

  const hasCredentials = Boolean(data?.credentials && data.credentials.length > 0)

  return (
    <div className="space-y-4">
      <div className="flex items-center gap-2">
        <KeyRound className="h-5 w-5 text-muted-foreground" />
        <h1 className="text-xl font-semibold">凭据管理</h1>
        {selectedIds.size > 0 && (
          <div className="flex items-center gap-2">
            <Badge variant="secondary">已选择 {selectedIds.size} 个</Badge>
            <Button onClick={deselectAll} size="sm" variant="ghost">
              取消选择
            </Button>
          </div>
        )}
      </div>

      {/* 工具栏：批量操作 + 导入导出 + 添加 */}
      <div className="flex flex-wrap gap-2">
        {selectedIds.size > 0 && (
          <>
            <Button onClick={manager.handleBatchVerify} size="sm" variant="outline">
              <CheckCircle2 className="h-4 w-4 mr-2" />
              批量验活
            </Button>
            <Button
              onClick={manager.handleBatchForceRefresh}
              size="sm"
              variant="outline"
              disabled={manager.batchRefreshing}
            >
              <RefreshCw className={`h-4 w-4 mr-2 ${manager.batchRefreshing ? 'animate-spin' : ''}`} />
              {manager.batchRefreshing
                ? `刷新中... ${manager.batchRefreshProgress.current}/${manager.batchRefreshProgress.total}`
                : '批量刷新 Token'}
            </Button>
            <Button onClick={manager.handleBatchResetFailure} size="sm" variant="outline">
              <RotateCcw className="h-4 w-4 mr-2" />
              恢复异常
            </Button>
            <Button
              onClick={manager.handleBatchDelete}
              size="sm"
              variant="destructive"
              disabled={manager.selectedDisabledCount === 0}
              title={manager.selectedDisabledCount === 0 ? '只能删除已禁用凭据' : undefined}
            >
              <Trash2 className="h-4 w-4 mr-2" />
              批量删除
            </Button>
            <Button onClick={manager.handleBatchExport} size="sm" variant="outline">
              <Save className="h-4 w-4 mr-2" />
              导出选中
            </Button>
          </>
        )}
        {manager.verifying && !manager.verifyDialogOpen && (
          <Button onClick={() => manager.setVerifyDialogOpen(true)} size="sm" variant="secondary">
            <CheckCircle2 className="h-4 w-4 mr-2 animate-spin" />
            验活中... {manager.verifyProgress.current}/{manager.verifyProgress.total}
          </Button>
        )}
        {hasCredentials && (
          <Button
            onClick={manager.handleQueryCurrentPageInfo}
            size="sm"
            variant="outline"
            disabled={manager.queryingInfo}
          >
            <RefreshCw className={`h-4 w-4 mr-2 ${manager.queryingInfo ? 'animate-spin' : ''}`} />
            {manager.queryingInfo
              ? `查询中... ${manager.queryInfoProgress.current}/${manager.queryInfoProgress.total}`
              : '查询信息'}
          </Button>
        )}
        {hasCredentials && (
          <Button
            onClick={manager.handleClearAll}
            size="sm"
            variant="outline"
            className="text-destructive hover:text-destructive"
            disabled={manager.disabledCredentialCount === 0}
            title={manager.disabledCredentialCount === 0 ? '没有可清除的已禁用凭据' : undefined}
          >
            <Trash2 className="h-4 w-4 mr-2" />
            清除已禁用
          </Button>
        )}
        <Button onClick={() => manager.setKamImportDialogOpen(true)} size="sm" variant="outline">
          <FileUp className="h-4 w-4 mr-2" />
          Kiro Account Manager 导入
        </Button>
        <Button onClick={() => manager.setBatchImportDialogOpen(true)} size="sm" variant="outline">
          <Upload className="h-4 w-4 mr-2" />
          批量导入
        </Button>
        {hasCredentials && (
          <Button onClick={manager.handleExportAll} size="sm" variant="outline">
            <Save className="h-4 w-4 mr-2" />
            导出全部
          </Button>
        )}
        <Button onClick={() => manager.setAddDialogOpen(true)} size="sm">
          <Plus className="h-4 w-4 mr-2" />
          添加凭据
        </Button>
      </div>

      {!hasCredentials ? (
        <Card>
          <CardContent className="py-8 text-center text-muted-foreground">
            暂无凭据
          </CardContent>
        </Card>
      ) : (
        <>
          <div className="grid gap-4 md:grid-cols-2 lg:grid-cols-3">
            {currentCredentials.map((credential) => (
              <CredentialCard
                key={credential.id}
                credential={credential}
                onViewBalance={handleViewBalance}
                onEdit={handleEditCredential}
                selected={selectedIds.has(credential.id)}
                onToggleSelect={() => toggleSelect(credential.id)}
                balance={balanceMap.get(credential.id) || null}
                loadingBalance={loadingBalanceIds.has(credential.id)}
              />
            ))}
          </div>

          {/* 分页控件 */}
          {manager.totalPages > 1 && (
            <div className="mt-6 flex flex-wrap items-center justify-center gap-4">
              <Button
                variant="outline"
                size="sm"
                onClick={() => manager.setCurrentPage((p) => Math.max(1, p - 1))}
                disabled={manager.currentPage === 1}
              >
                上一页
              </Button>
              <span className="text-sm text-muted-foreground">
                第 {manager.currentPage} / {manager.totalPages} 页（共 {data?.credentials.length} 个凭据）
              </span>
              <Button
                variant="outline"
                size="sm"
                onClick={() => manager.setCurrentPage((p) => Math.min(manager.totalPages, p + 1))}
                disabled={manager.currentPage === manager.totalPages}
              >
                下一页
              </Button>
            </div>
          )}
        </>
      )}
    </div>
  )
}
