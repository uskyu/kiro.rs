import { Receipt } from 'lucide-react'
import { CacheSimulationPanel } from '@/components/cache-simulation-panel'
import { ModelPromptsPanel } from '@/components/model-prompts-panel'

export function BillingPage() {
  return (
    <div className="space-y-6">
      <div className="flex items-center gap-2">
        <Receipt className="h-5 w-5 text-muted-foreground" />
        <h1 className="text-xl font-semibold">计费</h1>
      </div>

      <CacheSimulationPanel />
      <ModelPromptsPanel />
    </div>
  )
}
