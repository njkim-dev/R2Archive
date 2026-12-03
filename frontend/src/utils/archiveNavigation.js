import { ARCHIVE_BASE, isXyxMode, SERVER_LINKS } from './serverMode.js'

export const ARCHIVE_HOME_URL = 'https://r2archive.com/?refresh=home'

export const ADMIN_TOOLS = [
  { section: 'admin', path: '/shop/admin', label: '이미지 검색 검수' },
  { section: 'analytics', path: '/analytics', label: '접속 통계' },
  { section: 'repairAdmin', path: '/game-repair/admin', label: '게임 복구 관리' },
]

export function archiveSection(pathname) {
  if (pathname === '/shop/encore' || pathname === '/shop/encore/') return 'encore'
  if (ADMIN_TOOLS.some(tool => tool.path === pathname.replace(/\/$/, ''))) return 'admin'
  if (pathname.startsWith('/shop')) return 'shop'
  if (pathname.startsWith('/myhome')) return 'home'
  if (pathname.startsWith('/game-repair')) return 'repair'
  if (pathname.startsWith('/feedback')) return 'feedback'
  return 'music'
}

export function navigationTarget(section, { base = ARCHIVE_BASE, host = globalThis.location?.hostname || '', xyx = isXyxMode() } = {}) {
  if (section === 'kr' || section === 'xyx') {
    const ownBase = section === 'kr' ? '/music' : '/xyx'
    const local = !base && !['r2archive.com', 'xyx.r2archive.com'].includes(host)
    if (base === ownBase || local && section === (xyx ? 'xyx' : 'kr') || !base && host === 'xyx.r2archive.com' && section === 'xyx') return { to: '/' }
    return { href: SERVER_LINKS[section] }
  }
  if (section === 'music') return base || !['r2archive.com', 'xyx.r2archive.com'].includes(host) ? { to: '/' } : { href: xyx ? '/xyx/' : '/music/' }
  if (section === 'feedback' && ['r2archive.com', 'xyx.r2archive.com'].includes(host)) return base === '/music' ? { to: '/feedback' } : { href: 'https://r2archive.com/music/feedback' }
  const path = ADMIN_TOOLS.find(tool => tool.section === section)?.path
    || { encore: '/shop/encore', shop: '/shop', home: '/myhome', repair: '/game-repair', feedback: '/feedback' }[section]
  return base || host === 'xyx.r2archive.com' ? { href: `https://r2archive.com${path}` } : { to: path }
}
