import { useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { toast } from 'sonner'
import { storage } from '@/lib/storage'
import { Card, CardContent } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { TopNav, type TabKey } from '@/components/layout/TopNav'
import { OverviewPage } from '@/components/pages/OverviewPage'
import { CredentialsPage } from '@/components/pages/CredentialsPage'
import { SchedulingPage } from '@/components/pages/SchedulingPage'
import { BillingPage } from '@/components/pages/BillingPage'
import { CompactionPage } from '@/components/pages/CompactionPage'
import { SettingsPage } from '@/components/pages/SettingsPage'
import { BalanceDialog } from '@/components/balance-dialog'
import { AddCredentialDialog } from '@/components/add-credential-dialog'
import { BatchImportDialog } from '@/components/batch-import-dialog'
import { KamImportDialog } from '@/components/kam-import-dialog'
import { BatchVerifyDialog } from '@/components/batch-verify-dialog'
import { EditCredentialDialog } from '@/components/edit-credential-dialog'
import { useCredentialManager } from '@/hooks/use-credential-manager'

interface DashboardProps {
  onLogout: () => void
}

export function Dashboard({ onLogout }: DashboardProps) {
  const [activeTab, setActiveTab] = useState<TabKey>('overview')
  const [darkMode, setDarkMode] = useState(() => {
    if (typeof window !== 'undefined') {
      return document.documentElement.classList.contains('dark')
    }
    return false
  })

  const queryClient = useQueryClient()
  const manager = useCredentialManager()

  const toggleDarkMode = () => {
    setDarkMode(!darkMode)
    document.documentElement.classList.toggle('dark')
  }

  const handleRefresh = () => {
    manager.refetch()
    queryClient.invalidateQueries({ queryKey: ['stats'] })
    queryClient.invalidateQueries({ queryKey: ['loadBalancingMode'] })
    toast.success('已刷新')
  }

  const handleLogout = () => {
    storage.removeApiKey()
    queryClient.clear()
    onLogout()
  }

  if (manager.isLoading) {
    return (
      <div className="min-h-screen flex items-center justify-center bg-background">
        <div className="text-center">
          <div className="animate-spin rounded-full h-12 w-12 border-b-2 border-primary mx-auto mb-4"></div>
          <p className="text-muted-foreground">加载中...</p>
        </div>
      </div>
    )
  }

  if (manager.error) {
    return (
      <div className="min-h-screen flex items-center justify-center bg-background p-4">
        <Card className="w-full max-w-md">
          <CardContent className="pt-6 text-center">
            <div className="text-red-500 mb-4">加载失败</div>
            <p className="text-muted-foreground mb-4">{(manager.error as Error).message}</p>
            <div className="space-x-2">
              <Button onClick={() => manager.refetch()}>重试</Button>
              <Button variant="outline" onClick={handleLogout}>重新登录</Button>
            </div>
          </CardContent>
        </Card>
      </div>
    )
  }

  return (
    <div className="min-h-screen bg-background">
      <TopNav
        activeTab={activeTab}
        onTabChange={setActiveTab}
        onRefresh={handleRefresh}
        onLogout={handleLogout}
        darkMode={darkMode}
        onToggleDarkMode={toggleDarkMode}
      />

      <main className="mx-auto w-full max-w-7xl px-4 py-6 md:px-8">
        {activeTab === 'overview' && <OverviewPage manager={manager} />}
        {activeTab === 'credentials' && <CredentialsPage manager={manager} />}
        {activeTab === 'scheduling' && <SchedulingPage />}
        {activeTab === 'billing' && <BillingPage />}
        {activeTab === 'compaction' && <CompactionPage />}
        {activeTab === 'settings' && <SettingsPage manager={manager} onLogout={handleLogout} />}
      </main>

      {/* 全局对话框：挂在外壳上，切换 tab 不丢状态 */}
      <BalanceDialog
        credentialId={manager.selectedCredentialId}
        open={manager.balanceDialogOpen}
        onOpenChange={manager.setBalanceDialogOpen}
      />
      <AddCredentialDialog
        open={manager.addDialogOpen}
        onOpenChange={manager.setAddDialogOpen}
      />
      <BatchImportDialog
        open={manager.batchImportDialogOpen}
        onOpenChange={manager.setBatchImportDialogOpen}
      />
      <KamImportDialog
        open={manager.kamImportDialogOpen}
        onOpenChange={manager.setKamImportDialogOpen}
      />
      <BatchVerifyDialog
        open={manager.verifyDialogOpen}
        onOpenChange={manager.setVerifyDialogOpen}
        verifying={manager.verifying}
        progress={manager.verifyProgress}
        results={manager.verifyResults}
        onCancel={manager.handleCancelVerify}
      />
      <EditCredentialDialog
        credential={manager.editingCredential}
        open={manager.editDialogOpen}
        onOpenChange={manager.setEditDialogOpen}
      />
    </div>
  )
}
