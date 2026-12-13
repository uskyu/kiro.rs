import { useState, useEffect, useRef } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { toast } from 'sonner'
import {
  useCredentials,
  useDeleteCredential,
  useResetFailure,
  useSetBulkConcurrency,
} from '@/hooks/use-credentials'
import { getCredentialBalance, forceRefreshToken, exportCredentials, setCredentialDisabled } from '@/api/credentials'
import { extractErrorMessage } from '@/lib/utils'
import type { BalanceResponse, CredentialStatusItem } from '@/types/api'
import type { VerifyResult } from '@/components/batch-verify-dialog'

export const CREDENTIALS_PER_PAGE = 12

/**
 * 凭据管理相关的共享状态与操作。
 *
 * 在 Dashboard 壳层调用一次，页面通过 props 复用，避免重复维护
 * selectedIds、对话框开关、批量任务进度等状态。
 */
export function useCredentialManager() {
  const queryClient = useQueryClient()
  const { data, isLoading, error, refetch } = useCredentials()
  const { mutate: deleteCredential } = useDeleteCredential()
  const { mutate: resetFailure } = useResetFailure()
  const { mutate: setBulkConcurrency, isPending: isSettingBulkConcurrency } = useSetBulkConcurrency()

  // 对话框
  const [selectedCredentialId, setSelectedCredentialId] = useState<number | null>(null)
  const [balanceDialogOpen, setBalanceDialogOpen] = useState(false)
  const [addDialogOpen, setAddDialogOpen] = useState(false)
  const [batchImportDialogOpen, setBatchImportDialogOpen] = useState(false)
  const [kamImportDialogOpen, setKamImportDialogOpen] = useState(false)
  const [verifyDialogOpen, setVerifyDialogOpen] = useState(false)
  const [editDialogOpen, setEditDialogOpen] = useState(false)
  const [editingCredential, setEditingCredential] = useState<CredentialStatusItem | null>(null)

  // 选择与分页
  const [selectedIds, setSelectedIds] = useState<Set<number>>(new Set())
  const [currentPage, setCurrentPage] = useState(1)

  // 批量验活
  const [verifying, setVerifying] = useState(false)
  const [verifyProgress, setVerifyProgress] = useState({ current: 0, total: 0 })
  const [verifyResults, setVerifyResults] = useState<Map<number, VerifyResult>>(new Map())
  const cancelVerifyRef = useRef(false)

  // 余额查询
  const [balanceMap, setBalanceMap] = useState<Map<number, BalanceResponse>>(new Map())
  const [loadingBalanceIds, setLoadingBalanceIds] = useState<Set<number>>(new Set())
  const [queryingInfo, setQueryingInfo] = useState(false)
  const [queryInfoProgress, setQueryInfoProgress] = useState({ current: 0, total: 0 })

  // 批量刷新 Token
  const [batchRefreshing, setBatchRefreshing] = useState(false)
  const [batchRefreshProgress, setBatchRefreshProgress] = useState({ current: 0, total: 0 })

  // 批量并发上限
  const [bulkConcurrencyDraft, setBulkConcurrencyDraft] = useState('25')

  const totalPages = Math.ceil((data?.credentials.length || 0) / CREDENTIALS_PER_PAGE)
  const startIndex = (currentPage - 1) * CREDENTIALS_PER_PAGE
  const currentCredentials = data?.credentials.slice(startIndex, startIndex + CREDENTIALS_PER_PAGE) || []
  const disabledCredentialCount = data?.credentials.filter((credential) => credential.disabled).length || 0
  const selectedDisabledCount = Array.from(selectedIds).filter((id) => {
    const credential = data?.credentials.find((c) => c.id === id)
    return Boolean(credential?.disabled)
  }).length

  // 当凭据列表变化时重置到第一页
  useEffect(() => {
    setCurrentPage(1)
  }, [data?.credentials.length])

  // 只保留当前仍存在的凭据缓存，避免删除后残留旧数据
  useEffect(() => {
    if (!data?.credentials) {
      setBalanceMap(new Map())
      setLoadingBalanceIds(new Set())
      return
    }

    const validIds = new Set(data.credentials.map((credential) => credential.id))

    setBalanceMap((prev) => {
      const next = new Map<number, BalanceResponse>()
      prev.forEach((value, id) => {
        if (validIds.has(id)) {
          next.set(id, value)
        }
      })
      return next.size === prev.size ? prev : next
    })

    setLoadingBalanceIds((prev) => {
      if (prev.size === 0) {
        return prev
      }
      const next = new Set<number>()
      prev.forEach((id) => {
        if (validIds.has(id)) {
          next.add(id)
        }
      })
      return next.size === prev.size ? prev : next
    })
  }, [data?.credentials])

  const handleViewBalance = (id: number) => {
    setSelectedCredentialId(id)
    setBalanceDialogOpen(true)
  }

  const handleEditCredential = (credential: CredentialStatusItem) => {
    setEditingCredential(credential)
    setEditDialogOpen(true)
  }

  // 选择管理
  const toggleSelect = (id: number) => {
    const newSelected = new Set(selectedIds)
    if (newSelected.has(id)) {
      newSelected.delete(id)
    } else {
      newSelected.add(id)
    }
    setSelectedIds(newSelected)
  }

  const deselectAll = () => {
    setSelectedIds(new Set())
  }

  // 批量删除（仅删除已禁用项）
  const handleBatchDelete = async () => {
    if (selectedIds.size === 0) {
      toast.error('请先选择要删除的凭据')
      return
    }

    const disabledIds = Array.from(selectedIds).filter((id) => {
      const credential = data?.credentials.find((c) => c.id === id)
      return Boolean(credential?.disabled)
    })

    if (disabledIds.length === 0) {
      toast.error('选中的凭据中没有已禁用项')
      return
    }

    const skippedCount = selectedIds.size - disabledIds.length
    const skippedText = skippedCount > 0 ? `（将跳过 ${skippedCount} 个未禁用凭据）` : ''

    if (!confirm(`确定要删除 ${disabledIds.length} 个已禁用凭据吗？此操作无法撤销。${skippedText}`)) {
      return
    }

    let successCount = 0
    let failCount = 0

    for (const id of disabledIds) {
      try {
        await new Promise<void>((resolve, reject) => {
          deleteCredential(id, {
            onSuccess: () => {
              successCount++
              resolve()
            },
            onError: (err) => {
              failCount++
              reject(err)
            },
          })
        })
      } catch {
        // 错误已在 onError 中处理
      }
    }

    const skippedResultText = skippedCount > 0 ? `，已跳过 ${skippedCount} 个未禁用凭据` : ''

    if (failCount === 0) {
      toast.success(`成功删除 ${successCount} 个已禁用凭据${skippedResultText}`)
    } else {
      toast.warning(`删除已禁用凭据：成功 ${successCount} 个，失败 ${failCount} 个${skippedResultText}`)
    }

    deselectAll()
  }

  // 批量恢复异常
  const handleBatchResetFailure = async () => {
    if (selectedIds.size === 0) {
      toast.error('请先选择要恢复的凭据')
      return
    }

    const failedIds = Array.from(selectedIds).filter((id) => {
      const cred = data?.credentials.find((c) => c.id === id)
      return cred && cred.failureCount > 0
    })

    if (failedIds.length === 0) {
      toast.error('选中的凭据中没有失败的凭据')
      return
    }

    let successCount = 0
    let failCount = 0

    for (const id of failedIds) {
      try {
        await new Promise<void>((resolve, reject) => {
          resetFailure(id, {
            onSuccess: () => {
              successCount++
              resolve()
            },
            onError: (err) => {
              failCount++
              reject(err)
            },
          })
        })
      } catch {
        // 错误已在 onError 中处理
      }
    }

    if (failCount === 0) {
      toast.success(`成功恢复 ${successCount} 个凭据`)
    } else {
      toast.warning(`成功 ${successCount} 个，失败 ${failCount} 个`)
    }

    deselectAll()
  }

  // 批量刷新 Token
  const handleBatchForceRefresh = async () => {
    if (selectedIds.size === 0) {
      toast.error('请先选择要刷新的凭据')
      return
    }

    const enabledIds = Array.from(selectedIds).filter((id) => {
      const cred = data?.credentials.find((c) => c.id === id)
      return cred && !cred.disabled
    })

    if (enabledIds.length === 0) {
      toast.error('选中的凭据中没有启用的凭据')
      return
    }

    setBatchRefreshing(true)
    setBatchRefreshProgress({ current: 0, total: enabledIds.length })

    let successCount = 0
    let failCount = 0

    for (let i = 0; i < enabledIds.length; i++) {
      try {
        await forceRefreshToken(enabledIds[i])
        successCount++
      } catch {
        failCount++
      }
      setBatchRefreshProgress({ current: i + 1, total: enabledIds.length })
    }

    setBatchRefreshing(false)
    queryClient.invalidateQueries({ queryKey: ['credentials'] })

    if (failCount === 0) {
      toast.success(`成功刷新 ${successCount} 个凭据的 Token`)
    } else {
      toast.warning(`刷新 Token：成功 ${successCount} 个，失败 ${failCount} 个`)
    }

    deselectAll()
  }

  // 一键清除所有已禁用凭据
  const handleClearAll = async () => {
    if (!data?.credentials || data.credentials.length === 0) {
      toast.error('没有可清除的凭据')
      return
    }

    const disabledCredentials = data.credentials.filter((credential) => credential.disabled)

    if (disabledCredentials.length === 0) {
      toast.error('没有可清除的已禁用凭据')
      return
    }

    if (!confirm(`确定要清除所有 ${disabledCredentials.length} 个已禁用凭据吗？此操作无法撤销。`)) {
      return
    }

    let successCount = 0
    let failCount = 0

    for (const credential of disabledCredentials) {
      try {
        await new Promise<void>((resolve, reject) => {
          deleteCredential(credential.id, {
            onSuccess: () => {
              successCount++
              resolve()
            },
            onError: (err) => {
              failCount++
              reject(err)
            },
          })
        })
      } catch {
        // 错误已在 onError 中处理
      }
    }

    if (failCount === 0) {
      toast.success(`成功清除所有 ${successCount} 个已禁用凭据`)
    } else {
      toast.warning(`清除已禁用凭据：成功 ${successCount} 个，失败 ${failCount} 个`)
    }

    deselectAll()
  }

  // 查询当前页凭据信息（逐个查询，避免瞬时并发）
  const handleQueryCurrentPageInfo = async () => {
    if (currentCredentials.length === 0) {
      toast.error('当前页没有可查询的凭据')
      return
    }

    const ids = currentCredentials
      .filter((credential) => !credential.disabled)
      .map((credential) => credential.id)

    if (ids.length === 0) {
      toast.error('当前页没有可查询的启用凭据')
      return
    }

    setQueryingInfo(true)
    setQueryInfoProgress({ current: 0, total: ids.length })

    let successCount = 0
    let failCount = 0

    for (let i = 0; i < ids.length; i++) {
      const id = ids[i]

      setLoadingBalanceIds((prev) => {
        const next = new Set(prev)
        next.add(id)
        return next
      })

      try {
        const balance = await getCredentialBalance(id)
        successCount++

        setBalanceMap((prev) => {
          const next = new Map(prev)
          next.set(id, balance)
          return next
        })
      } catch {
        failCount++
      } finally {
        setLoadingBalanceIds((prev) => {
          const next = new Set(prev)
          next.delete(id)
          return next
        })
      }

      setQueryInfoProgress({ current: i + 1, total: ids.length })
    }

    setQueryingInfo(false)

    if (failCount === 0) {
      toast.success(`查询完成：成功 ${successCount}/${ids.length}`)
    } else {
      toast.warning(`查询完成：成功 ${successCount} 个，失败 ${failCount} 个`)
    }
  }

  // 批量导出凭据
  const handleBatchExport = async () => {
    if (selectedIds.size === 0) {
      toast.error('请先选择要导出的凭据')
      return
    }

    try {
      const ids = Array.from(selectedIds)
      const credentials = await exportCredentials(ids)

      if (credentials.length === 0) {
        toast.error('没有找到可导出的凭据')
        return
      }

      // 生成 JSON 文件并下载
      const json = JSON.stringify(credentials, null, 2)
      const blob = new Blob([json], { type: 'application/json' })
      const url = URL.createObjectURL(blob)
      const a = document.createElement('a')
      a.href = url
      a.download = `credentials-export-${new Date().toISOString().slice(0, 10)}.json`
      document.body.appendChild(a)
      a.click()
      document.body.removeChild(a)
      URL.revokeObjectURL(url)

      toast.success(`已导出 ${credentials.length} 个凭据`)
    } catch (error) {
      toast.error('导出失败: ' + extractErrorMessage(error))
    }
  }

  // 导出全部凭据
  const handleExportAll = async () => {
    if (!data?.credentials || data.credentials.length === 0) {
      toast.error('没有可导出的凭据')
      return
    }

    try {
      const ids = data.credentials.map((c) => c.id)
      const credentials = await exportCredentials(ids)

      const json = JSON.stringify(credentials, null, 2)
      const blob = new Blob([json], { type: 'application/json' })
      const url = URL.createObjectURL(blob)
      const a = document.createElement('a')
      a.href = url
      a.download = `credentials-all-${new Date().toISOString().slice(0, 10)}.json`
      document.body.appendChild(a)
      a.click()
      document.body.removeChild(a)
      URL.revokeObjectURL(url)

      toast.success(`已导出全部 ${credentials.length} 个凭据`)
    } catch (error) {
      toast.error('导出失败: ' + extractErrorMessage(error))
    }
  }

  // 批量验活
  const handleBatchVerify = async () => {
    if (selectedIds.size === 0) {
      toast.error('请先选择要验活的凭据')
      return
    }

    // 初始化状态
    setVerifying(true)
    cancelVerifyRef.current = false
    const ids = Array.from(selectedIds)
    setVerifyProgress({ current: 0, total: ids.length })

    let successCount = 0

    // 初始化结果，所有凭据状态为 pending
    const initialResults = new Map<number, VerifyResult>()
    ids.forEach((id) => {
      initialResults.set(id, { id, status: 'pending' })
    })
    setVerifyResults(initialResults)
    setVerifyDialogOpen(true)

    // 开始验活
    for (let i = 0; i < ids.length; i++) {
      // 检查是否取消
      if (cancelVerifyRef.current) {
        toast.info('已取消验活')
        break
      }

      const id = ids[i]

      // 更新当前凭据状态为 verifying
      setVerifyResults((prev) => {
        const newResults = new Map(prev)
        newResults.set(id, { id, status: 'verifying' })
        return newResults
      })

      try {
        const balance = await getCredentialBalance(id)
        successCount++

        // 更新为成功状态
        setVerifyResults((prev) => {
          const newResults = new Map(prev)
          newResults.set(id, {
            id,
            status: 'success',
            usage: `${balance.currentUsage}/${balance.usageLimit}`,
          })
          return newResults
        })
      } catch (error) {
        // 更新为失败状态
        setVerifyResults((prev) => {
          const newResults = new Map(prev)
          newResults.set(id, {
            id,
            status: 'failed',
            error: extractErrorMessage(error),
          })
          return newResults
        })
      }

      // 更新进度
      setVerifyProgress({ current: i + 1, total: ids.length })

      // 添加延迟防止封号（最后一个不需要延迟）
      if (i < ids.length - 1 && !cancelVerifyRef.current) {
        await new Promise((resolve) => setTimeout(resolve, 2000))
      }
    }

    setVerifying(false)

    if (!cancelVerifyRef.current) {
      toast.success(`验活完成：成功 ${successCount}/${ids.length}`)
    }
  }

  // 取消验活
  const handleCancelVerify = () => {
    cancelVerifyRef.current = true
    setVerifying(false)
  }

  // 清空全部凭据（危险操作：后端要求先禁用才能删除）
  const handleClearAllCredentials = async () => {
    if (!data?.credentials || data.credentials.length === 0) {
      toast.error('没有可清空的凭据')
      return
    }

    const total = data.credentials.length
    if (
      !confirm(
        `确定要清空全部 ${total} 个凭据吗？将逐个禁用后再删除，此操作无法撤销，可能导致服务中断。`
      )
    ) {
      return
    }

    let successCount = 0
    let failCount = 0

    for (const credential of data.credentials) {
      try {
        if (!credential.disabled) {
          await setCredentialDisabled(credential.id, true)
        }
        await deleteCredential(credential.id)
        successCount++
      } catch {
        failCount++
      }
    }

    queryClient.invalidateQueries({ queryKey: ['credentials'] })

    if (failCount === 0) {
      toast.success(`已清空全部 ${successCount} 个凭据`)
    } else {
      toast.warning(`清空凭据：成功 ${successCount} 个，失败 ${failCount} 个`)
    }

    deselectAll()
  }

  // 批量设置并发上限
  const handleApplyBulkConcurrency = () => {
    const value = parseInt(bulkConcurrencyDraft, 10)
    if (isNaN(value) || value <= 0) {
      toast.error('并发上限必须是正整数')
      return
    }

    const ids = data?.credentials.map((credential) => credential.id) || []
    if (ids.length === 0) {
      toast.error('没有可设置的凭据')
      return
    }

    setBulkConcurrency(
      { ids, maxConcurrency: value },
      {
        onSuccess: (res) => toast.success(res.message || `已将 ${ids.length} 个凭据的并发上限设为 ${value}`),
        onError: (error) => toast.error(`设置失败: ${extractErrorMessage(error)}`),
      }
    )
  }

  return {
    // 数据
    data,
    isLoading,
    error,
    refetch,
    totalPages,
    currentPage,
    setCurrentPage,
    currentCredentials,
    disabledCredentialCount,
    selectedDisabledCount,
    // 选择
    selectedIds,
    toggleSelect,
    deselectAll,
    // 余额
    balanceMap,
    loadingBalanceIds,
    queryingInfo,
    queryInfoProgress,
    // 批量任务
    batchRefreshing,
    batchRefreshProgress,
    verifying,
    verifyProgress,
    verifyResults,
    // 对话框
    selectedCredentialId,
    balanceDialogOpen,
    setBalanceDialogOpen,
    addDialogOpen,
    setAddDialogOpen,
    batchImportDialogOpen,
    setBatchImportDialogOpen,
    kamImportDialogOpen,
    setKamImportDialogOpen,
    verifyDialogOpen,
    setVerifyDialogOpen,
    editDialogOpen,
    setEditDialogOpen,
    editingCredential,
    // 批量并发
    bulkConcurrencyDraft,
    setBulkConcurrencyDraft,
    isSettingBulkConcurrency,
    // 操作
    handleViewBalance,
    handleEditCredential,
    handleBatchDelete,
    handleBatchResetFailure,
    handleBatchForceRefresh,
    handleClearAll,
    handleQueryCurrentPageInfo,
    handleBatchExport,
    handleExportAll,
    handleBatchVerify,
    handleCancelVerify,
    handleApplyBulkConcurrency,
    handleClearAllCredentials,
  }
}

export type CredentialManager = ReturnType<typeof useCredentialManager>
