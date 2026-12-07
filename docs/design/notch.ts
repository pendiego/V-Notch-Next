// V-Notch Next design board, built with figcraft: `npx tsx notch.ts` writes notch-design.svg and .png.
// Images in assets/ are real offscreen snapshots of the Slint notch (`vnotch.exe --snapshot-window notch`, scale 2).
import { Figure } from 'figcraft'
import { readFileSync } from 'node:fs'

const W = 2100
const fig = new Figure(W, 3000, { bg: '#16181d' })
const MUTED = '#9aa3b2', FG = '#f2f4f8'
const dim = (f: string) => {
  // PNG header: width at byte 16, height at byte 20 (big endian).
  const b = readFileSync(`assets/${f}.png`)
  return [b.readUInt32BE(16) / 2, b.readUInt32BE(20) / 2] as const
}
// figcraft places text by its centre: size the box to the text and offset so the left edge sits at x.
const tw = (s: string, fs: number) => Math.ceil(s.length * fs * 0.5) + 8
const left = (s: string, x: number, y: number, fs: number, color: string, bold = false) =>
  fig.text(s, { pos: [x + tw(s, fs) / 2, y + (fs + 10) / 2], size: [tw(s, fs), fs + 10], fontSize: fs, color, bold })
const title = (s: string, y: number) => left(s, 60, y, 26, FG, true)
const note = (s: string, x: number, y: number, _w = 0) => left(s, x, y, 13, MUTED)

left('V-Notch Next: notch design', 60, 40, 44, FG, true)
note('Slint notch, snapshots at 1x. Window font Segoe UI Variable Display. Black silhouette, white active tab, #ffffff99 inactive glyphs.', 60, 100, 1700)

// 1. Folded pill
title('1  Folded pill content', 150)
const pills = ['idle', 'charging', 'music', 'sensors', 'timer', 'privacy', 'voice', 'recording', 'download', 'pet', 'garland', 'ai']
let x = 60, y = 210, rowH = 0
for (const p of pills) {
  const [w, h] = dim(`pill_${p}`)
  if (x + w > W - 60) { x = 60; y += rowH + 56; rowH = 0 }
  fig.image(`assets/pill_${p}.png`, { pos: [x, y], size: [w, h] })
  note(p, x, y + h + 6, w)
  x += w + 40; rowH = Math.max(rowH, h)
}
y += rowH + 80

// 2. Pages
title('2  Expanded pages', y); y += 60
const pages = ['media', 'timer', 'controls', 'battery_full', 'aiusage', 'audiomixer', 'camera', 'notes', 'secondary']
const names: Record<string, string> = { battery_full: 'battery', aiusage: 'AI usage', audiomixer: 'audio mixer', secondary: 'clipboard tray' }
x = 60; rowH = 0
for (const p of pages) {
  const [w, h] = dim(`page_${p}`)
  if (x + w > W - 60) { x = 60; y += rowH + 56; rowH = 0 }
  fig.rect('', { pos: [x - 6, y - 6], size: [w + 12, h + 12], fill: '#0c0d10', stroke: '#2a2e38', radius: 12 })
  fig.image(`assets/page_${p}.png`, { pos: [x, y], size: [w, h] })
  note(names[p] ?? p, x, y + h + 12, w)
  x += w + 50; rowH = Math.max(rowH, h)
}
y += rowH + 90

// 3. Structure
title('3  Structure', y); y += 60
const box = (t: string, px: number, py: number, w: number, fill: string) =>
  fig.rect(t, { pos: [px, py], size: [w, 64], fill, radius: 8, stroke: '#3a4050', color: '#101216' })
const host = box('host.rs: window, region, tray, input', 60, y, 420, '#bcd7ff')
const shell = box('shell.rs: tweens, tabs, pages', 560, y, 420, '#c8f0d2')
const view = box('shell.slint + NotchBridge', 1060, y, 420, '#ffe3a8')
const pg = box('NotchPage trait + <Name>Bridge', 1560, y, 480, '#f3c6ff')
fig.arrow(host, shell, { head: 'stealth', color: MUTED, label: 'tick, pointer' })
fig.arrow(shell, view, { head: 'stealth', color: MUTED, label: 'properties' })
fig.arrow(view, pg, { head: 'stealth', color: MUTED, label: 'active page' })
const pill = box('pill.rs + PillCx: folded content', 560, y + 130, 420, '#c8f0d2')
const ovl = box('overlay: greeting, banners, HUD', 1060, y + 130, 420, '#ffe3a8')
fig.arrow(shell, pill, { head: 'stealth', color: MUTED, from: 'bottom', to: 'top' })
fig.arrow(view, ovl, { head: 'stealth', color: MUTED, from: 'bottom', to: 'top' })
y += 260

// 4. Tokens
title('4  Tokens', y); y += 60
const sw: [string, string][] = [
  ['notch #000000', '#000000'], ['active tab #ffffff', '#ffffff'], ['inactive #ffffff99', '#8b8b8b'],
  ['pin on #f5c84b', '#f5c84b'], ['update #30D158', '#30d158'], ['timer / alert #ff9f0a', '#ff9f0a'], ['clipboard accent', '#f5c84b'],
]
sw.forEach(([t, c], i) => {
  fig.rect('', { pos: [60 + i * 280, y], size: [64, 64], fill: c, stroke: '#3a4050', radius: 10 })
  note(t, 60 + i * 280 + 76, y + 22, 190)
})
y += 110
note('Geometry (DIPs): nav slot 28, glyph 18, pill-gap 2, gear centre 25.6 from right, pin 81.2 (178 on clipboard), page boxes 480x147 to 620x378.', 60, y, 1900)
note('Motion: expand/collapse cubic-bezier(0.32, 0.72, 0, 1); idle notch draws no frames; folded edge drift 30 fps.', 60, y + 26, 1900)

await fig.export('notch-design.svg', { fit: true, margin: 40 })
await fig.export('notch-design.png', { fit: true, margin: 40 })
