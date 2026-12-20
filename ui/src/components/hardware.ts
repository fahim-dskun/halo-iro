import type { ChannelMapping, DeviceCategory, DeviceTemplate } from '../types';
import type { Color } from '../settings';
import type { Point } from '../painting';
import { getHardwarePalette, type HardwarePalette } from '../themes.ts';

type Key = Point & { w: number; h: number };
type Ctx = CanvasRenderingContext2D;
export type Layout = {
  kind: 'keyboard' | 'ram' | 'fan' | 'gpu' | 'strip' | 'bulb' | 'panel' | 'bar' | 'headset';
  category?: DeviceCategory;
  template?: DeviceTemplate;
  points: Key[];
  center: Point;
  w: number;
  h: number;
  radius: number;
  caps?: Key[];
};

const DEFAULT_PALETTE = getHardwarePalette('dark');

function lightText(d: ChannelMapping) {
  return `${d.device_id ?? ''} ${d.hardware_label ?? ''} ${d.auto_nickname ?? ''} ${d.nickname ?? ''}`.toLowerCase();
}

export function isNetworkLight(d: ChannelMapping) {
  return (d.device_id ?? '').startsWith('net-') || d.bus === 'NetworkWled';
}

export function previewLedCount(d: ChannelMapping) {
  return shape(d) === 'bulb' ? 1 : Math.max(1, d.led_count);
}

export function shape(d: ChannelMapping): Layout['kind'] {
  if (d.template === 'keyboard' || d.category === 'keyboard') return 'keyboard';
  if (d.template === 'ram_stick' || d.category === 'ram') return 'ram';
  if (
    ['case_fan', 'mirrored_fan_hub', 'aio_pump'].includes(d.template) ||
    ['case_fans', 'aio_cooler'].includes(d.category ?? '')
  ) {
    return 'fan';
  }
  if (d.template === 'gpu' || d.category === 'gpu') return 'gpu';
  if (d.category === 'headset') return 'headset';
  if (isNetworkLight(d)) {
    const text = lightText(d);
    if (text.includes('nanoleaf')) return 'panel';
    if (text.includes('elgato')) return 'bar';
    if (d.led_count <= 1 || /yeelight|wiz|govee|lifx|hue|kasa|bulb/.test(text)) return 'bulb';
  }
  return 'strip';
}

// Six rows in key units. Gaps and navigation keys follow the 82-key ANSI map.
const ones = (n: number) => Array<number>(n).fill(1);
const ansi = [
  [1, ...ones(12), 1],
  [...ones(13), 2, 1],
  [1.5, ...ones(12), 1.5, 1],
  [1.75, ...ones(11), 2.25, 1],
  [2.25, ...ones(10), 1.75, 1, 1],
  [1.25, 1.25, 1.25, 6.25, 1, 1, 1, 1, 1, 1],
];

function keyboard(n: number): Key[] {
  if (n === 82) {
    return ansi.flatMap((row, r) => {
      let x = 0;
      return row.map((w, i) => {
        if (
          (r === 0 && [1, 5, 9, 13].includes(i)) ||
          (r > 0 && r < 5 && i === row.length - 1) ||
          (r === 5 && i === 7)
        ) {
          x += 0.25;
        }
        const arrow = (r === 4 && i === 12) || (r === 5 && i >= 7);
        const key = { x: x + w / 2, y: r + 0.5 + (r === 0 ? 0 : arrow ? 0.5 : 0.25), w: w - 0.12, h: 0.88 };
        x += w;
        return key;
      });
    });
  }
  const rows = n < 12 ? 1 : n <= 70 ? 5 : 6;
  const cols = Math.ceil(n / rows);
  return Array.from({ length: rows }, (_, r) => {
    const count = Math.floor(n / rows) + (r < n % rows ? 1 : 0);
    const sizes = ones(count);
    if (rows > 1 && count >= 8) {
      if (r === rows - 1) sizes[Math.floor(count * 0.4)] = 5.5;
      else if (r === rows - 2) {
        sizes[0] = 2.25;
        sizes[count - 1] = 2.5;
      } else if (r === rows - 3) {
        sizes[0] = 1.75;
        sizes[count - 1] = 2.25;
      } else if (r === rows - 4) sizes[0] = 1.5;
    }
    const unit = 16.25 / sizes.reduce((a, b) => a + b, 0);
    let left = 0;
    return sizes.map((size) => {
      const w = size * unit;
      const key = { x: left + w / 2, y: ((r + 0.5) * 6.5) / rows, w: w * 0.89, h: Math.min((6.5 / rows) * 0.87, 16 / cols) };
      left += w;
      return key;
    });
  }).flat();
}

export function geometry(dev: ChannelMapping, width: number, height: number): Layout {
  const kind = shape(dev);
  const n = previewLedCount(dev);
  const ratio = { keyboard: 2.48, ram: 0.245, fan: 1, gpu: 3.7, strip: 7, bulb: 1, panel: 1, bar: 2.6, headset: 1.42 }[kind];
  const w = Math.min(width, height * ratio) * 0.94;
  const h = w / ratio;
  const cx = width / 2;
  const cy = height / 2;
  const center = { x: cx, y: cy };
  const keys = kind === 'keyboard' ? keyboard(n === 1 ? 82 : n) : [];
  const keyRect = (k: Key) => {
    const u = w / 17;
    return { x: cx + (k.x - 8.125) * u, y: cy + (k.y - 3.25) * u, w: k.w * u, h: k.h * u };
  };
  if (kind === 'keyboard' && n === 1) {
    return {
      kind,
      category: dev.category,
      template: dev.template,
      center,
      w,
      h,
      points: [{ ...center, w: w * 0.94, h: h * 0.93 }],
      radius: 1,
      caps: keys.map(keyRect),
    };
  }
  const points = Array.from({ length: n }, (_, i) => {
    if (kind === 'keyboard') return keyRect(keys[i]);
    if (kind === 'fan') {
      const t = (i / n) * 2 * Math.PI;
      const r = w * 0.413;
      const size = Math.min(w * 0.094, (r * 5.8) / n);
      return { x: cx + r * Math.cos(t), y: cy + r * Math.sin(t), w: size, h: size };
    }
    const f = (i + 0.5) / n - 0.5;
    if (kind === 'ram') return { x: cx - w * 0.08, y: cy + f * h * 0.9, w: w * 0.44, h: (h * 0.83) / n };
    if (kind === 'bulb') {
      const bulb = bulbMetrics(w, h, cx, cy);
      return { x: bulb.x, y: bulb.domeY, w: bulb.domeW, h: bulb.domeH };
    }
    if (kind === 'bar') return { x: cx + f * w * 0.78, y: cy, w: (w * 0.72) / n, h: h * 0.42 };
    if (kind === 'headset') {
      const cup = headsetMetrics(w, h, cx, cy);
      if (n === 1) return { x: cx, y: cup.cupY, w: cup.cupX * 2 + cup.shellW, h: cup.shellH };
      const side = i === 0 ? -1 : 1;
      return { x: cx + side * cup.cupX, y: cup.cupY, w: cup.shellW, h: cup.shellH };
    }
    if (kind === 'panel') {
      const cols = Math.max(1, Math.ceil(Math.sqrt(n)));
      const rows = Math.max(1, Math.ceil(n / cols));
      const col = i % cols;
      const row = Math.floor(i / cols);
      const size = Math.min(w / (cols + 0.4), h / (rows + 0.4)) * 0.78;
      return {
        x: cx + (col - (cols - 1) / 2) * size * 1.05,
        y: cy + (row - (rows - 1) / 2) * size * 0.92,
        w: size,
        h: size,
      };
    }
    return { x: cx + f * w * 0.93, y: cy - (kind === 'gpu' ? h * 0.31 : 0), w: (w * 0.86) / n, h: h * (kind === 'gpu' ? 0.13 : 0.52) };
  });
  const radius = Math.max(0.2, Math.min(...points.map((p) => Math.min(p.w, p.h))) * 0.54);
  return { kind, category: dev.category, template: dev.template, center, w, h, points, radius };
}

function rect(c: Ctx, x: number, y: number, w: number, h: number, r: number) {
  c.beginPath();
  c.roundRect(x - w / 2, y - h / 2, w, h, r);
  c.fill();
}

function headsetMetrics(w: number, h: number, x: number, y: number) {
  return {
    x,
    y,
    w,
    h,
    bandY: y + h * 0.28,
    bandOuter: w * 0.43,
    bandInner: w * 0.315,
    sliderW: w * 0.085,
    sliderH: h * 0.17,
    cupX: w * 0.30,
    cupY: y + h * 0.20,
    shellW: w * 0.20,
    shellH: h * 0.54,
    padW: w * 0.11,
    padH: h * 0.46,
    tilt: 0.18,
  };
}

function headsetBand(c: Ctx, cup: ReturnType<typeof headsetMetrics>) {
  const start = Math.PI * 1.08;
  const end = Math.PI * 1.92;
  c.beginPath();
  c.arc(cup.x, cup.bandY, cup.bandOuter, start, end);
  c.arc(cup.x, cup.bandY, cup.bandInner, end, start, true);
  c.closePath();
}

function headsetCup(c: Ctx, cup: ReturnType<typeof headsetMetrics>, side: number, part: 'shell' | 'pad') {
  const cx = cup.x + side * cup.cupX;
  c.save();
  c.translate(cx, cup.cupY);
  c.rotate(side * cup.tilt);
  c.beginPath();
  if (part === 'shell') {
    c.ellipse(side * cup.shellW * 0.08, 0, cup.shellW * 0.52, cup.shellH * 0.50, 0, 0, Math.PI * 2);
  } else {
    c.ellipse(-side * cup.shellW * 0.28, cup.shellH * 0.02, cup.padW * 0.55, cup.padH * 0.48, 0, 0, Math.PI * 2);
  }
  c.restore();
}

function bulbMetrics(w: number, h: number, x: number, y: number) {
  const domeR = w * 0.22;
  const domeY = y - h * 0.18;
  const bodyTop = domeY + domeR * 0.02;
  const bodyBottom = y + h * 0.14;
  const bodyTopW = domeR * 1.96;
  const bodyBottomW = domeR * 1.28;
  const screwTop = bodyBottom + h * 0.01;
  const screwBottom = y + h * 0.38;
  const screwW = domeR * 0.86;
  return {
    x,
    y,
    domeR,
    domeY,
    domeW: domeR * 2,
    domeH: domeR * 2,
    top: domeY - domeR,
    bodyTop,
    bodyBottom,
    bodyTopW,
    bodyBottomW,
    screwTop,
    screwBottom,
    screwW,
  };
}

function bulbBody(c: Ctx, bulb: ReturnType<typeof bulbMetrics>) {
  const { x, bodyTop, bodyBottom, bodyTopW, bodyBottomW } = bulb;
  const mid = bodyTop + (bodyBottom - bodyTop) * 0.55;
  c.beginPath();
  c.moveTo(x - bodyTopW / 2, bodyTop);
  c.lineTo(x + bodyTopW / 2, bodyTop);
  c.bezierCurveTo(x + bodyTopW / 2, mid, x + bodyBottomW / 2 + bodyTopW * 0.04, bodyBottom - (bodyBottom - bodyTop) * 0.2, x + bodyBottomW / 2, bodyBottom);
  c.quadraticCurveTo(x, bodyBottom + (bodyBottom - bodyTop) * 0.06, x - bodyBottomW / 2, bodyBottom);
  c.bezierCurveTo(x - bodyBottomW / 2 - bodyTopW * 0.04, bodyBottom - (bodyBottom - bodyTop) * 0.2, x - bodyTopW / 2, mid, x - bodyTopW / 2, bodyTop);
  c.closePath();
}

function bulbDome(c: Ctx, bulb: ReturnType<typeof bulbMetrics>) {
  const { x, domeY, domeR } = bulb;
  c.beginPath();
  c.arc(x, domeY, domeR, Math.PI * 1.02, -Math.PI * 0.02);
  c.quadraticCurveTo(x, domeY + domeR * 0.18, x - domeR, domeY);
  c.closePath();
}

function bulbScrew(c: Ctx, bulb: ReturnType<typeof bulbMetrics>, palette: HardwarePalette) {
  const { x, screwTop, screwBottom, screwW, bodyBottomW } = bulb;
  c.fillStyle = palette.bladeBg;
  c.beginPath();
  c.moveTo(x - bodyBottomW * 0.38, bulb.bodyBottom - 1);
  c.lineTo(x + bodyBottomW * 0.38, bulb.bodyBottom - 1);
  c.lineTo(x + screwW / 2, screwTop + (screwBottom - screwTop) * 0.12);
  c.lineTo(x - screwW / 2, screwTop + (screwBottom - screwTop) * 0.12);
  c.closePath();
  c.fill();
  c.strokeStyle = palette.caseBorder;
  c.lineWidth = 1;
  c.stroke();
  c.fillStyle = palette.ledOffRing;
  c.beginPath();
  c.moveTo(x - screwW / 2, screwTop);
  c.lineTo(x + screwW / 2, screwTop);
  c.lineTo(x + screwW * 0.34, screwBottom - screwW * 0.16);
  c.quadraticCurveTo(x, screwBottom + screwW * 0.1, x - screwW * 0.34, screwBottom - screwW * 0.16);
  c.closePath();
  c.fill();
  c.stroke();
  c.strokeStyle = palette.hubBg;
  c.lineWidth = 1.15;
  for (let i = 0; i < 4; i++) {
    const t = (i + 0.55) / 4.4;
    const yy = screwTop + (screwBottom - screwTop - screwW * 0.22) * t;
    const half = screwW * (0.48 - t * 0.08);
    c.beginPath();
    c.moveTo(x - half, yy);
    c.quadraticCurveTo(x, yy + screwW * 0.08, x + half, yy);
    c.stroke();
  }
}

export function drawCase(c: Ctx, layout: Layout, palette: HardwarePalette = DEFAULT_PALETTE) {
  const { kind, category, template, w, h, center: { x, y } } = layout;
  const rCorner = Math.min(w, h) * 0.11;

  if (kind !== 'headset') {
    c.fillStyle = palette.caseBg;
    c.lineWidth = 1.25;
    c.strokeStyle = palette.caseBorder;
    rect(c, x, y, w, h, rCorner);
    c.stroke();
  }

  if (kind === 'headset') {
    const cup = headsetMetrics(w, h, x, y);
    c.lineJoin = 'round';
    c.lineCap = 'round';

    for (const side of [-1, 1]) {
      const sliderX = x + side * (cup.bandOuter + cup.bandInner) * 0.48;
      const sliderY = cup.bandY + Math.sin(Math.PI * 1.08) * ((cup.bandOuter + cup.bandInner) / 2);
      c.strokeStyle = palette.bladeBg;
      c.lineWidth = Math.max(3, h * 0.048);
      c.beginPath();
      c.moveTo(sliderX, sliderY + cup.sliderH * 0.28);
      c.lineTo(x + side * cup.cupX, cup.cupY - cup.shellH * 0.34);
      c.stroke();
      c.strokeStyle = palette.caseBorder;
      c.lineWidth = 1;
      c.stroke();

      headsetCup(c, cup, side, 'shell');
      c.fillStyle = palette.bladeBg;
      c.fill();
      c.strokeStyle = palette.caseBorder;
      c.lineWidth = 1.2;
      c.stroke();

      c.fillStyle = palette.bladeBg;
      c.beginPath();
      c.roundRect(sliderX - cup.sliderW / 2, sliderY - cup.sliderH / 2, cup.sliderW, cup.sliderH, cup.sliderW * 0.28);
      c.fill();
      c.strokeStyle = palette.caseBorder;
      c.lineWidth = 1.15;
      c.stroke();
    }

    headsetBand(c, cup);
    c.fillStyle = palette.bladeBg;
    c.fill();
    c.strokeStyle = palette.caseBorder;
    c.lineWidth = 1.2;
    c.stroke();
    c.beginPath();
    c.arc(x, cup.bandY, (cup.bandOuter + cup.bandInner) / 2, Math.PI * 1.18, Math.PI * 1.82);
    c.strokeStyle = palette.wellBg;
    c.lineWidth = Math.max(1.6, h * 0.028);
    c.stroke();
  } else if (kind === 'gpu' || kind === 'fan') {
    const ring = (cx: number, cy: number, r: number) => {
      c.save();
      c.translate(cx, cy);
      c.fillStyle = palette.wellBg;
      c.beginPath();
      c.arc(0, 0, r, 0, 2 * Math.PI);
      c.fill();
      c.strokeStyle = palette.caseBorder;
      c.lineWidth = 1;
      c.stroke();

      c.fillStyle = palette.bladeBg;
      for (let j = 0; j < 9; j++) {
        c.rotate((Math.PI * 2) / 9);
        c.beginPath();
        c.moveTo(0, -r * 0.1);
        c.quadraticCurveTo(-r * 0.35, -r * 0.58, -r * 0.1, -r * 0.93);
        c.quadraticCurveTo(r * 0.24, -r * 0.99, r * 0.38, -r * 0.78);
        c.quadraticCurveTo(0, -r * 0.65, r * 0.18, -r * 0.12);
        c.fill();
      }
      c.fillStyle = palette.hubBg;
      c.beginPath();
      c.arc(0, 0, r * 0.3, 0, Math.PI * 2);
      c.fill();
      c.strokeStyle = palette.caseBorder;
      c.stroke();
      c.restore();
    };

    if (kind === 'gpu') {
      for (let i = -1; i <= 1; i++) {
        ring(x + i * w * 0.31, y + h * 0.13, h * 0.315);
      }
    } else if (category === 'aio_cooler' || template === 'aio_pump') {
      c.fillStyle = palette.wellBg;
      rect(c, x, y, w * 0.72, h * 0.72, rCorner * 0.8);
      c.strokeStyle = palette.caseBorder;
      c.stroke();
      c.fillStyle = palette.hubBg;
      c.beginPath();
      c.arc(x, y, w * 0.2, 0, Math.PI * 2);
      c.fill();
      c.stroke();
    } else {
      ring(x, y, w * 0.35);
      c.fillStyle = palette.bladeBg;
      for (const a of [-1, 1]) {
        for (const b of [-1, 1]) {
          rect(c, x + a * w * 0.41, y + b * w * 0.41, w * 0.06, w * 0.06, w * 0.03);
        }
      }
    }
  } else if (kind === 'ram') {
    c.fillStyle = palette.wellBg;
    rect(c, x + w * 0.12, y, w * 0.34, h * 0.9, 2);
    c.fillStyle = palette.pinBg;
    for (let i = 0; i < 32; i++) {
      if (i !== 13) rect(c, x + w * 0.445, y + h * 0.027 * (i - 15.5), w * 0.085, h * 0.019, 1);
    }
  } else if (category === 'mouse' || template === 'mouse') {
    c.fillStyle = palette.wellBg;
    rect(c, x, y - h * 0.18, w * 0.09, h * 0.22, 3);
  } else if (kind === 'bulb') {
    const bulb = bulbMetrics(w, h, x, y);
    bulbScrew(c, bulb, palette);
    c.fillStyle = palette.hubBg;
    bulbBody(c, bulb);
    c.fill();
    c.strokeStyle = palette.caseBorder;
    c.lineWidth = 1.15;
    c.stroke();
    c.fillStyle = palette.wellBg;
    bulbDome(c, bulb);
    c.fill();
    c.stroke();
  } else if (kind === 'bar') {
    c.fillStyle = palette.wellBg;
    rect(c, x, y, w * 0.86, h * 0.42, h * 0.16);
    c.strokeStyle = palette.caseBorder;
    c.stroke();
  }
}

export function drawLight(
  c: Ctx,
  l: Layout,
  i: number,
  color: Color,
  hover: boolean,
  palette: HardwarePalette = DEFAULT_PALETTE,
) {
  if (l.caps) {
    const board = { ...l, points: l.caps, caps: undefined };
    l.caps.forEach((_, j) => drawLight(c, board, j, color, false, palette));
    if (hover) {
      c.strokeStyle = palette.caseBorder;
      c.lineWidth = 2;
      rectOutline(c, l.center.x, l.center.y, l.w, l.h);
    }
    return;
  }
  const { x, y, w, h } = l.points[i];
  const peak = Math.max(color.r, color.g, color.b);
  const boost = peak > 0 ? Math.max(1, (96 + (159 * peak) / 255) / peak) : 1;
  const fill = peak
    ? 'rgb(' + [color.r, color.g, color.b].map((v) => Math.min(255, Math.round(v * boost))).join(',') + ')'
    : palette.ledOff;
  const size = Math.min(w, h);
  c.shadowColor = peak ? fill : 'transparent';
  c.shadowBlur = peak ? Math.min(18, size * 0.85) : 0;
  c.fillStyle = fill;
  if (l.kind === 'fan') {
    const angle = (i / l.points.length) * Math.PI * 2;
    const step = Math.PI / l.points.length;
    c.beginPath();
    c.arc(l.center.x, l.center.y, l.w * 0.413, angle - step * 0.96, angle + step * 0.96);
    c.strokeStyle = fill;
    c.lineWidth = l.w * 0.086;
    c.stroke();
    if (i === 0) {
      c.beginPath();
      c.arc(l.center.x, l.center.y, l.w * 0.073, 0, Math.PI * 2);
      c.strokeStyle = fill;
      c.lineWidth = l.w * 0.014;
      c.stroke();
    }
  }
  if (l.kind === 'bulb') {
    const bulb = bulbMetrics(l.w, l.h, l.center.x, l.center.y);
    bulbDome(c, bulb);
    if (peak) {
      const glow = c.createLinearGradient(bulb.x, bulb.top, bulb.x, bulb.domeY + bulb.domeR * 0.2);
      glow.addColorStop(0, 'rgb(' + [color.r, color.g, color.b].map((v) => Math.min(255, Math.round(v * boost + (255 - v * boost) * 0.35))).join(',') + ')');
      glow.addColorStop(1, fill);
      c.fillStyle = glow;
    }
    c.fill();
    c.shadowBlur = 0;
    c.save();
    bulbDome(c, bulb);
    c.clip();
    c.fillStyle = peak ? 'rgba(255,255,255,0.28)' : 'rgba(255,255,255,0.12)';
    c.beginPath();
    c.ellipse(bulb.x - bulb.domeR * 0.22, bulb.domeY - bulb.domeR * 0.28, bulb.domeR * 0.28, bulb.domeR * 0.16, -0.5, 0, Math.PI * 2);
    c.fill();
    c.restore();
    c.strokeStyle = peak ? palette.caseBorder : palette.ledOffRing;
    c.lineWidth = 1;
    bulbDome(c, bulb);
    c.stroke();
    if (hover) {
      c.strokeStyle = palette.caseBorder;
      c.lineWidth = 2;
      c.stroke();
    }
    return;
  }
  if (l.kind === 'headset') {
    const cup = headsetMetrics(l.w, l.h, l.center.x, l.center.y);
    const sides = l.points.length === 1 ? [-1, 1] : [i === 0 ? -1 : 1];
    for (const side of sides) {
      headsetCup(c, cup, side, 'shell');
      c.strokeStyle = fill;
      c.lineWidth = Math.max(2.2, cup.shellW * 0.22);
      c.stroke();
      c.shadowBlur = 0;
      headsetCup(c, cup, side, 'pad');
      c.fillStyle = palette.wellBg;
      c.fill();
      c.strokeStyle = palette.caseBorder;
      c.lineWidth = 1;
      c.stroke();
    }
    if (hover) {
      c.strokeStyle = palette.caseBorder;
      c.lineWidth = 2;
      for (const side of sides) {
        headsetCup(c, cup, side, 'shell');
        c.stroke();
      }
    }
    return;
  }
  if (l.kind === 'panel') {
    c.beginPath();
    for (let k = 0; k < 6; k++) {
      const a = (Math.PI / 3) * k - Math.PI / 6;
      const px = x + Math.cos(a) * size * 0.48;
      const py = y + Math.sin(a) * size * 0.48;
      if (k === 0) c.moveTo(px, py);
      else c.lineTo(px, py);
    }
    c.closePath();
    c.fill();
    c.shadowBlur = 0;
    if (hover) {
      c.strokeStyle = palette.caseBorder;
      c.lineWidth = 2;
      c.stroke();
    }
    return;
  }
  rect(c, x, y, w, h, l.kind === 'keyboard' ? size * 0.17 : size * 0.35);
  c.shadowBlur = 0;

  if (!peak) {
    c.strokeStyle = palette.ledOffRing;
    c.lineWidth = 0.75;
    c.beginPath();
    c.roundRect(x - w / 2, y - h / 2, w, h, l.kind === 'keyboard' ? size * 0.17 : size * 0.35);
    c.stroke();
  }

  if (l.kind === 'keyboard') {
    c.fillStyle = palette.keycapBg;
    rect(c, x, y - h * 0.035, w * 0.84, h * 0.78, size * 0.12);
    c.fillStyle = fill;
    rect(c, x, y, w * 0.28, h * 0.14, size * 0.06);
  }
  if (hover) {
    c.strokeStyle = palette.caseBorder;
    c.lineWidth = 2;
    rectOutline(c, x, y, w, h);
  }
}

function rectOutline(c: Ctx, x: number, y: number, w: number, h: number) {
  c.beginPath();
  c.roundRect(x - w / 2 - 1, y - h / 2 - 1, w + 2, h + 2, 3);
  c.stroke();
}
