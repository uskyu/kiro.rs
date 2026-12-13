import type { LucideIcon } from 'lucide-react'
import { GitBranch, KeyRound, LayoutDashboard, LogOut, Minimize2, Moon, Receipt, RefreshCw, Server, Settings, Sun } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { cn } from '@/lib/utils'

export type TabKey = 'overview' | 'credentials' | 'scheduling' | 'billing' | 'compaction' | 'settings'

interface NavTab {
  key: TabKey
  label: string
  icon: LucideIcon
}

const NAV_TABS: NavTab[] = [
  { key: 'overview', label: '总览', icon: LayoutDashboard },
  { key: 'credentials', label: '凭据', icon: KeyRound },
  { key: 'scheduling', label: '调度', icon: GitBranch },
  { key: 'billing', label: '计费', icon: Receipt },
  { key: 'compaction', label: '压缩', icon: Minimize2 },
  { key: 'settings', label: '设置', icon: Settings },
]

interface TopNavProps {
  activeTab: TabKey
  onTabChange: (tab: TabKey) => void
  onRefresh: () => void
  onLogout: () => void
  darkMode: boolean
  onToggleDarkMode: () => void
}

export function TopNav({
  activeTab,
  onTabChange,
  onRefresh,
  onLogout,
  darkMode,
  onToggleDarkMode,
}: TopNavProps) {
  return (
    <header className="sticky top-0 z-50 w-full border-b bg-background/95 backdrop-blur supports-[backdrop-filter]:bg-background/60">
      <div className="flex h-14 min-w-0 items-center gap-3 px-4 md:px-8">
        {/* Logo / 标题 */}
        <div className="flex shrink-0 items-center gap-2">
          <Server className="h-5 w-5" />
          <span className="hidden whitespace-nowrap font-semibold sm:inline">Kiro Admin</span>
        </div>

        {/* Tab 导航：窄屏横向滚动，不溢出 */}
        <nav
          className="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto [-ms-overflow-style:none] [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
          aria-label="主导航"
        >
          {NAV_TABS.map((tab) => {
            const active = tab.key === activeTab
            const Icon = tab.icon
            return (
              <button
                key={tab.key}
                type="button"
                onClick={() => onTabChange(tab.key)}
                aria-current={active ? 'page' : undefined}
                className={cn(
                  'inline-flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-md px-3 py-1.5 text-sm font-medium transition-colors',
                  active
                    ? 'bg-primary text-primary-foreground'
                    : 'text-muted-foreground hover:bg-accent hover:text-accent-foreground'
                )}
              >
                <Icon className="hidden h-4 w-4 sm:block" />
                {tab.label}
              </button>
            )
          })}
        </nav>

        {/* 右侧操作 */}
        <div className="flex shrink-0 items-center gap-1">
          <Button variant="ghost" size="icon" onClick={onToggleDarkMode} title="切换深色模式">
            {darkMode ? <Sun className="h-5 w-5" /> : <Moon className="h-5 w-5" />}
          </Button>
          <Button variant="ghost" size="icon" onClick={onRefresh} title="刷新">
            <RefreshCw className="h-5 w-5" />
          </Button>
          <Button variant="ghost" size="icon" onClick={onLogout} title="登出">
            <LogOut className="h-5 w-5" />
          </Button>
        </div>
      </div>
    </header>
  )
}
