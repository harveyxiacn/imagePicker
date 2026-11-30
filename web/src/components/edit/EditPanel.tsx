import { useTranslation } from 'react-i18next'
import type { Photo } from '@/api/types'
import { useEdit, type EditTab } from '@/stores/edit'
import { AiPanel, BasicPanel, SharpenPanel } from './BasicPanels'
import { GradingPanel, HslPanel } from './ColorPanels'
import { CropPanel } from './CropPanel'
import { CurvesPanel } from './CurvesPanel'
import { DetailPanel } from './DetailPanel'
import { EffectsPanel } from './EffectsPanel'
import { HairPanel } from './HairPanel'
import { Histogram } from './Histogram'
import { LocalPanel } from './LocalPanel'
import { PortraitPanel } from './PortraitPanel'
import { PresetsPanel } from './PresetsPanel'
import { RepairPanel } from './RepairPanel'

const TABS: EditTab[] = ['all', 'color', 'local', 'portrait', 'repair', 'presets']

/** Right column of the edit page: live histogram, category tabs and adjustment panels. */
export function EditPanel({ photo }: { photo: Photo }) {
  const { t } = useTranslation()
  const tab = useEdit((s) => s.activeTab)
  const setTab = useEdit((s) => s.setActiveTab)
  const show = (group: Exclude<EditTab, 'all'>) => tab === 'all' || tab === group

  return (
    <div className="flex flex-col" data-testid="edit-panel">
      <Histogram />
      <div className="sticky top-0 z-10 flex items-center gap-0.5 border-b border-line bg-panel px-2 py-1.5" role="tablist" aria-label={t('edit.panel')} data-testid="edit-tabs">
        {TABS.map((id) => (
          <button
            key={id}
            role="tab"
            aria-selected={tab === id}
            className={`flex-1 rounded-control px-1.5 py-1 text-xs font-medium transition-colors ${
              tab === id ? 'bg-accent text-accent-fg' : 'text-muted hover:bg-bg hover:text-fg'
            }`}
            onClick={() => setTab(id)}
            data-testid={`edit-tab-${id}`}
          >
            {t(`edit.tab_${id}`)}
          </button>
        ))}
      </div>
      {show('color') && (
        <>
          <AiPanel />
          <BasicPanel />
          <CurvesPanel />
          <HslPanel />
          <GradingPanel />
        </>
      )}
      {show('local') && <LocalPanel photo={photo} />}
      {show('portrait') && (
        <>
          <PortraitPanel key={photo.id} photo={photo} />
          <HairPanel key={`h${photo.id}`} photo={photo} />
        </>
      )}
      {show('repair') && (
        <>
          <RepairPanel key={`r${photo.id}`} photo={photo} />
          <CropPanel photo={photo} />
          <DetailPanel />
          <SharpenPanel />
        </>
      )}
      {show('presets') && (
        <>
          <EffectsPanel />
          <PresetsPanel photoId={photo.id} />
        </>
      )}
    </div>
  )
}
