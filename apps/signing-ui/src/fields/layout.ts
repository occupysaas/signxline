import type { Content, Field, Place } from "../api.ts";

interface Item {
  field: Field;
  place: Place;
}

export function sheets(content: Content) {
  const groups = new Map<string, Item[]>();
  const pages = content.documents.flatMap(doc => doc.pages.map((size, index) => {
    const page = index + 1;
    const items: Item[] = [];
    groups.set(`${doc.id}/${page}`, items);
    return { ...size, document: doc.id, name: doc.name, page, items };
  }));
  for (const field of content.fields) {
    for (const place of field.places) {
      groups.get(`${place.document}/${place.page}`)?.push({ field, place });
    }
  }
  return pages;
}

type Sheet = ReturnType<typeof sheets>[number];

export function layout(sheet: Sheet, width: number) {
  const scale = width / sheet.width;
  const height = sheet.height * scale;
  let bottom = height;
  const boxes: { left: number; top: number; right: number; bottom: number }[] = [];
  const targets = sheet.items.map(({ field, place }, index) => {
    const w = Math.min(width, Math.max(24, place.width * scale));
    const h = Math.min(Math.max(height, 24), Math.max(24, place.height * scale));
    const cx = (place.x + place.width / 2) * scale;
    const cy = (place.y + place.height / 2) * scale;
    let x = cx - w / 2;
    let y = cy - h / 2;

    // For two small neighbours split the space halfway between their centres.
    // This keeps each mark at its tab coordinates inside its larger target.
    for (const neighbour of [sheet.items[index - 1], sheet.items[index + 1]]) {
      if (!neighbour) continue;
      const p = neighbour.place;
      const dx = (p.x + p.width / 2) * scale - cx;
      const dy = (p.y + p.height / 2) * scale - cy;
      if (Math.abs(dx) >= 24 || Math.abs(dy) >= 24) continue;
      if (Math.abs(dx) >= Math.abs(dy) && w === 24 && dx) {
        x = cx + dx / 2 - (dx > 0 ? w : 0);
      } else if (h === 24 && dy) {
        y = cy + dy / 2 - (dy > 0 ? h : 0);
      }
    }
    x = Math.max(0, Math.min(width - w, x));
    let left = x;
    let top = Math.max(0, Math.min(height - h, y));
    // Make room for neighbouring hit areas. At the right edge continue below.
    // Bound the search even for many tabs at the very same position.
    for (let attempts = 0; ; attempts++) {
      if (attempts === 16) {
        left = x;
        top = bottom;
        break;
      }
      const other = boxes.find(b => left < b.right && left + w > b.left && top < b.bottom && top + h > b.top);
      if (!other) break;
      if (other.right + w <= width) left = other.right;
      else {
        left = x;
        top = other.bottom;
      }
    }
    boxes.push({ left, top, right: left + w, bottom: top + h });
    bottom = Math.max(bottom, top + h);
    const style = {
      left: `${left}px`, top: `${top}px`, width: `${w}px`, height: `${h}px`,
      "--mark": `${Math.min(w, h, Math.min(place.width, place.height) * scale)}px`,
      "--cx": `${cx - left}px`,
      "--cy": `${cy - top}px`,
      "--column": `${width}px`,
      "--room": `${width - left}px`,
    };
    return { field, place, style };
  });
  return { ...sheet, height, bottom, targets };
}

export function imageWidth(width: number, ratio: number) {
  const pixels = width * ratio;
  return pixels <= 480 ? 480 : pixels <= 960 ? 960 : 1600;
}
