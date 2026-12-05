const saleEnds = Date.parse('2026-12-03T00:00:00+09:00')

export function isEncoreOpen(now = Date.now()) {
  return now < saleEnds
}
