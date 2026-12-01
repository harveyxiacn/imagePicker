import { AlertTriangle, BarChart3, CheckCircle2, Loader2, Sparkles } from 'lucide-react'
import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { useSessionInsights } from '@/api/queries'
import type { InsightsTip } from '@/api/types'
import { errorText } from '@/lib/errors'
import { aiScore100, formatAiScore, formatAiScoreOf100 } from '@/lib/score'
import { Modal } from './Modal'

interface Props {
  open: boolean
  onOpenChange: (open: boolean) => void
  sessionId: number
}

interface BucketRow {
  label: string
  count: number
  blurry: number
  avg_score?: number | null
}

function blurPct(blurry: number, count: number): number {
  return count > 0 ? Math.round((blurry / count) * 100) : 0
}

function formatTip(tip: InsightsTip, t: (k: string, opts?: Record<string, unknown>) => string): string {
  const p = tip.params ?? {}
  const normalized: Record<string, string | number> = {
    ...p,
    focal: p.focal ?? p.label ?? '',
    shutter: p.shutter ?? p.bucket ?? '',
    pct: p.pct ?? p.rate ?? 0,
    score: p.avg_score !== undefined ? (aiScore100(Number(p.avg_score)) ?? '–') : (p.score ?? '–'),
  }
  return t(`insights.tip_${tip.key}`, { ...normalized, defaultValue: tip.key })
}

function BucketTable({
  title,
  rows,
  showAvgScore,
  testId,
}: {
  title: string
  rows: BucketRow[]
  showAvgScore?: boolean
  testId: string
}) {
  const { t } = useTranslation()
  const nonEmpty = rows.filter((r) => r.count > 0)
  return (
    <section className="rounded-card border border-line bg-bg p-3" data-testid={testId}>
      <h3 className="mb-2 text-xs font-semibold text-fg">{title}</h3>
      {nonEmpty.length === 0 ? (
        <div className="py-3 text-center text-xs text-muted">{t('insights.noExifData')}</div>
      ) : (
        <table className="w-full text-left text-xs">
          <thead>
            <tr className="border-b border-line text-muted">
              <th className="pb-1.5 font-medium">{t('insights.colBucket')}</th>
              <th className="pb-1.5 text-right font-medium">{t('insights.colCount')}</th>
              <th className="pb-1.5 text-right font-medium">{t('insights.colBlurry')}</th>
              <th className="pb-1.5 text-right font-medium">{t('insights.colBlurRate')}</th>
              {showAvgScore && <th className="pb-1.5 text-right font-medium">{t('insights.colAvgScore')}</th>}
            </tr>
          </thead>
          <tbody>
            {nonEmpty.map((r) => {
              const rate = blurPct(r.blurry, r.count)
              const warn = r.blurry >= 2 && rate >= 25
              return (
                <tr key={r.label} className="border-b border-line/50 last:border-b-0">
                  <td className="py-1.5 font-medium text-fg">{r.label}</td>
                  <td className="tnum py-1.5 text-right text-fg">{r.count}</td>
                  <td className="tnum py-1.5 text-right text-muted">{r.blurry}</td>
                  <td className={`tnum py-1.5 text-right ${warn ? 'font-semibold text-warning' : 'text-muted'}`}>{rate}%</td>
                  {showAvgScore && <td className="tnum py-1.5 text-right text-fg">{formatAiScore(r.avg_score)}</td>}
                </tr>
              )
            })}
          </tbody>
        </table>
      )}
    </section>
  )
}

/** Session shooting insights dialog: overview KPIs, issue bars, focal/shutter tables, and coaching tips. */
export function InsightsDialog({ open, onOpenChange, sessionId }: Props) {
  const { t, i18n } = useTranslation()
  const q = useSessionInsights(sessionId, open && sessionId > 0)
  const data = q.data

  const issues = useMemo(() => {
    if (!data) return []
    return Object.entries(data.issue_counts)
      .filter(([, count]) => count > 0)
      .sort((a, b) => b[1] - a[1])
  }, [data])

  const maxIssueCount = useMemo(() => Math.max(1, ...issues.map(([, c]) => c)), [issues])

  return (
    <Modal
      open={open}
      onOpenChange={onOpenChange}
      title={t('insights.title')}
      description={t('insights.desc')}
      width="max-w-3xl"
      footer={
        <button type="button" className="btn" onClick={() => onOpenChange(false)}>
          {t('common.close')}
        </button>
      }
    >
      {q.isPending ? (
        <div className="flex h-52 items-center justify-center gap-2 text-muted" data-testid="insights-loading">
          <Loader2 size={18} className="animate-spin text-ai" />
          {t('library.loading')}
        </div>
      ) : q.isError ? (
        <div className="py-10 text-center text-sm text-danger">{errorText(q.error)}</div>
      ) : data ? (
        <div className="flex flex-col gap-4" data-testid="insights-dialog">
          {/* Overview KPIs */}
          <div className="grid grid-cols-3 gap-2.5" data-testid="insights-overview">
            <div className="rounded-card border border-line bg-bg px-3 py-2.5">
              <div className="text-[11px] text-muted">{t('insights.overviewTotal')}</div>
              <div className="tnum mt-0.5 text-lg font-semibold text-fg">{data.total.toLocaleString(i18n.language)}</div>
            </div>
            <div className="rounded-card border border-line bg-bg px-3 py-2.5">
              <div className="text-[11px] text-muted">{t('insights.overviewAnalyzed')}</div>
              <div className="tnum mt-0.5 text-lg font-semibold text-fg">
                {data.analyzed.toLocaleString(i18n.language)}
                <span className="ml-1 text-xs font-normal text-muted">
                  ({data.total > 0 ? Math.round((data.analyzed / data.total) * 100) : 0}%)
                </span>
              </div>
            </div>
            <div className="rounded-card border border-line bg-bg px-3 py-2.5">
              <div className="text-[11px] text-muted">{t('insights.overviewAvgScore')}</div>
              <div className="tnum mt-0.5 text-lg font-semibold text-accent-text">{formatAiScoreOf100(data.avg_score)}</div>
            </div>
          </div>

          {data.analyzed === 0 && (
            <div className="rounded-control border border-warning/40 bg-warning/10 px-3 py-2 text-xs text-warning">
              {t('insights.notAnalyzedHint')}
            </div>
          )}

          {/* Coaching tips */}
          <section className="flex flex-col gap-2" data-testid="insights-tips">
            <h3 className="flex items-center gap-1.5 text-xs font-semibold text-fg">
              <Sparkles size={13} className="text-ai" aria-hidden="true" />
              {t('insights.tipsTitle')}
            </h3>
            {data.tips.length === 0 ? (
              <div className="rounded-control border border-line bg-bg px-3 py-2 text-xs text-muted">{t('insights.tipsEmpty')}</div>
            ) : (
              <div className="flex flex-col gap-1.5">
                {data.tips.map((tip, i) => {
                  const isWarn = tip.kind === 'warning'
                  const isGood = tip.kind === 'positive' || tip.kind === 'good'
                  return (
                    <div
                      key={`${tip.key}-${i}`}
                      className={`flex items-start gap-2 rounded-control border px-3 py-2 text-xs ${
                        isWarn
                          ? 'border-warning/40 bg-warning/10 text-fg'
                          : isGood
                            ? 'border-success/40 bg-success/10 text-fg'
                            : 'border-ai/40 bg-ai/10 text-fg'
                      }`}
                      data-testid="insights-tip-card"
                    >
                      {isWarn ? (
                        <AlertTriangle size={14} className="mt-0.5 shrink-0 text-warning" aria-hidden="true" />
                      ) : isGood ? (
                        <CheckCircle2 size={14} className="mt-0.5 shrink-0 text-success" aria-hidden="true" />
                      ) : (
                        <Sparkles size={14} className="mt-0.5 shrink-0 text-ai" aria-hidden="true" />
                      )}
                      <span>{formatTip(tip, t)}</span>
                    </div>
                  )
                })}
              </div>
            )}
          </section>

          {/* Issues bar chart */}
          <section className="rounded-card border border-line bg-bg p-3" data-testid="insights-issues">
            <h3 className="mb-2.5 flex items-center gap-1.5 text-xs font-semibold text-fg">
              <BarChart3 size={13} className="text-muted" aria-hidden="true" />
              {t('insights.issuesTitle')}
            </h3>
            {issues.length === 0 ? (
              <div className="py-2 text-xs text-muted">{t('insights.issuesNone')}</div>
            ) : (
              <div className="flex flex-col gap-2">
                {issues.map(([key, count]) => {
                  const widthPct = Math.max(4, Math.round((count / maxIssueCount) * 100))
                  const sharePct = data.analyzed > 0 ? Math.round((count / data.analyzed) * 100) : 0
                  const barTone = key === 'blurry' || key === 'overexposed' || key === 'underexposed' ? 'bg-warning' : 'bg-ai'
                  return (
                    <div key={key} className="flex items-center gap-2 text-xs" data-testid="insights-issue-bar">
                      <span className="w-24 shrink-0 truncate text-fg">{t(`issue.${key}`, { defaultValue: key })}</span>
                      <div className="h-2.5 min-w-0 flex-1 overflow-hidden rounded-full bg-elevated">
                        <div className={`h-full rounded-full transition-all ${barTone}`} style={{ width: `${widthPct}%` }} />
                      </div>
                      <span className="tnum w-20 shrink-0 text-right text-muted">
                        {count} ({sharePct}%)
                      </span>
                    </div>
                  )
                })}
              </div>
            )}
          </section>

          {/* Focal length & shutter speed breakdown tables */}
          <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
            <BucketTable title={t('insights.focalTitle')} rows={data.focal_buckets} showAvgScore testId="insights-focal-table" />
            <BucketTable title={t('insights.shutterTitle')} rows={data.shutter_buckets} testId="insights-shutter-table" />
          </div>
        </div>
      ) : null}
    </Modal>
  )
}
