import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useEdit } from '@/stores/edit'

interface HistData {
  r: Uint32Array
  g: Uint32Array
  b: Uint32Array
  l: Uint32Array
  peak: number
  shadowClip: boolean
  highlightClip: boolean
}

const SAMPLE_MAX = 256
const CLIP_RATIO = 0.005

function computeHistogram(img: HTMLImageElement): HistData | null {
  const w0 = img.naturalWidth
  const h0 = img.naturalHeight
  if (!w0 || !h0) return null
  const scale = Math.min(1, SAMPLE_MAX / Math.max(w0, h0))
  const w = Math.max(1, Math.round(w0 * scale))
  const h = Math.max(1, Math.round(h0 * scale))
  const canvas = document.createElement('canvas')
  canvas.width = w
  canvas.height = h
  const ctx = canvas.getContext('2d', { willReadFrequently: true })
  if (!ctx) return null
  ctx.drawImage(img, 0, 0, w, h)
  let pixels: Uint8ClampedArray
  try {
    pixels = ctx.getImageData(0, 0, w, h).data
  } catch {
    return null
  }
  const r = new Uint32Array(256)
  const g = new Uint32Array(256)
  const b = new Uint32Array(256)
  const l = new Uint32Array(256)
  let shadows = 0
  let highlights = 0
  const total = w * h
  for (let i = 0; i < pixels.length; i += 4) {
    const rv = pixels[i]
    const gv = pixels[i + 1]
    const bv = pixels[i + 2]
    const lv = Math.round(0.2126 * rv + 0.7152 * gv + 0.0722 * bv)
    r[rv]++
    g[gv]++
    b[bv]++
    l[lv]++
    if (rv <= 1 && gv <= 1 && bv <= 1) shadows++
    if (rv >= 254 || gv >= 254 || bv >= 254) highlights++
  }
  // Ignore extreme 0 / 255 spikes when scaling vertical axis so midtones remain legible.
  let peak = 1
  for (let i = 2; i < 254; i++) {
    if (r[i] > peak) peak = r[i]
    if (g[i] > peak) peak = g[i]
    if (b[i] > peak) peak = b[i]
    if (l[i] > peak) peak = l[i]
  }
  return {
    r,
    g,
    b,
    l,
    peak,
    shadowClip: shadows / total > CLIP_RATIO,
    highlightClip: highlights / total > CLIP_RATIO,
  }
}

function drawChannel(ctx: CanvasRenderingContext2D, bins: Uint32Array, peak: number, w: number, h: number, color: string) {
  ctx.beginPath()
  ctx.moveTo(0, h)
  for (let i = 0; i < 256; i++) {
    const x = (i / 255) * w
    const y = h - Math.min(1, bins[i] / peak) * (h - 2)
    ctx.lineTo(x, y)
  }
  ctx.lineTo(w, h)
  ctx.closePath()
  ctx.fillStyle = color
  ctx.fill()
}

/** Compact live RGB + luminance histogram with clickable highlight/shadow clipping indicators. */
export function Histogram() {
  const { t } = useTranslation()
  const url = useEdit((s) => s.previewUrl)
  const clipOverlay = useEdit((s) => s.clipOverlay)
  const setClipOverlay = useEdit((s) => s.setClipOverlay)
  const canvasRef = useRef<HTMLCanvasElement>(null)
  const [clip, setClip] = useState({ shadow: false, highlight: false })

  useEffect(() => {
    if (!url) return
    let alive = true
    const img = new Image()
    img.crossOrigin = 'anonymous'
    img.onload = () => {
      if (!alive) return
      const data = computeHistogram(img)
      if (!data) return
      setClip({ shadow: data.shadowClip, highlight: data.highlightClip })
      const c = canvasRef.current
      if (!c) return
      const ctx = c.getContext('2d')
      if (!ctx) return
      const { width: w, height: h } = c
      ctx.clearRect(0, 0, w, h)
      // Subtle vertical zone guides (25%, 50%, 75%)
      ctx.strokeStyle = 'rgba(128,128,128,0.18)'
      ctx.lineWidth = 1
      for (const q of [0.25, 0.5, 0.75]) {
        const x = Math.round(w * q) + 0.5
        ctx.beginPath()
        ctx.moveTo(x, 0)
        ctx.lineTo(x, h)
        ctx.stroke()
      }
      ctx.globalCompositeOperation = 'lighter'
      drawChannel(ctx, data.r, data.peak, w, h, 'rgba(239, 68, 68, 0.42)')
      drawChannel(ctx, data.g, data.peak, w, h, 'rgba(34, 197, 94, 0.42)')
      drawChannel(ctx, data.b, data.peak, w, h, 'rgba(59, 130, 246, 0.42)')
      ctx.globalCompositeOperation = 'source-over'
      drawChannel(ctx, data.l, data.peak, w, h, 'rgba(220, 220, 220, 0.25)')
    }
    img.src = url
    return () => {
      alive = false
    }
  }, [url])

  return (
    <div className="border-b border-line px-3 py-2" data-testid="edit-histogram">
      <div className="mb-1 flex items-center justify-between text-[11px] text-muted">
        <button
          type="button"
          className={`flex items-center gap-1 rounded px-1 py-0.5 transition-colors hover:bg-bg ${clipOverlay ? 'bg-bg text-fg' : ''}`}
          aria-pressed={clipOverlay}
          onClick={() => setClipOverlay(!clipOverlay)}
          title={t('edit.clipShadows')}
          data-testid="clip-shadows"
        >
          <span className={`inline-block h-2 w-2 rounded-full ${clip.shadow ? 'bg-blue-500' : 'bg-line'}`} />
        </button>
        <span>{t('edit.histogram')}</span>
        <button
          type="button"
          className={`flex items-center gap-1 rounded px-1 py-0.5 transition-colors hover:bg-bg ${clipOverlay ? 'bg-bg text-fg' : ''}`}
          aria-pressed={clipOverlay}
          onClick={() => setClipOverlay(!clipOverlay)}
          title={t('edit.clipHighlights')}
          data-testid="clip-highlights"
        >
          <span className={`inline-block h-2 w-2 rounded-full ${clip.highlight ? 'bg-red-500' : 'bg-line'}`} />
        </button>
      </div>
      <canvas ref={canvasRef} width={296} height={64} className="block h-16 w-full rounded-control bg-bg/70" aria-label={t('edit.histogram')} />
    </div>
  )
}

/** Pixel-accurate highlight (red) and shadow (blue) clipping overlay rendered over the preview image. */
export function ClippingOverlay({ src }: { src: string | null }) {
  const canvasRef = useRef<HTMLCanvasElement>(null)

  useEffect(() => {
    const c = canvasRef.current
    if (!c || !src) return
    let alive = true
    const img = new Image()
    img.crossOrigin = 'anonymous'
    img.onload = () => {
      if (!alive || !canvasRef.current) return
      const w = img.naturalWidth
      const h = img.naturalHeight
      if (!w || !h) return
      // Cap overlay resolution for snappy dragging
      const scale = Math.min(1, 1024 / Math.max(w, h))
      const cw = Math.max(1, Math.round(w * scale))
      const ch = Math.max(1, Math.round(h * scale))
      c.width = cw
      c.height = ch
      const ctx = c.getContext('2d', { willReadFrequently: true })
      if (!ctx) return
      ctx.drawImage(img, 0, 0, cw, ch)
      try {
        const frame = ctx.getImageData(0, 0, cw, ch)
        const d = frame.data
        for (let i = 0; i < d.length; i += 4) {
          const r = d[i]
          const g = d[i + 1]
          const b = d[i + 2]
          if (r >= 254 || g >= 254 || b >= 254) {
            d[i] = 239
            d[i + 1] = 48
            d[i + 2] = 48
            d[i + 3] = 210
          } else if (r <= 1 && g <= 1 && b <= 1) {
            d[i] = 45
            d[i + 1] = 125
            d[i + 2] = 246
            d[i + 3] = 210
          } else {
            d[i + 3] = 0
          }
        }
        ctx.putImageData(frame, 0, 0)
      } catch {
        ctx.clearRect(0, 0, cw, ch)
      }
    }
    img.src = src
    return () => {
      alive = false
    }
  }, [src])

  return <canvas ref={canvasRef} className="pointer-events-none absolute inset-0 h-full w-full" data-testid="clipping-overlay" />
}
