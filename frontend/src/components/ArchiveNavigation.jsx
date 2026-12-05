import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { Link, useLocation, useNavigate } from 'react-router-dom'
import { ChevronRight, Home, LogIn, LogOut, Menu, MessageCircle, Music2, Pencil, ShieldCheck, ShoppingBag, UserRound, Wrench, X } from 'lucide-react'
import useStore from '../store/useStore'
import { ADMIN_TOOLS, ARCHIVE_HOME_URL, archiveSection, navigationTarget } from '../utils/archiveNavigation'
import ArchiveBrand from './ArchiveBrand'
import PageNavigation from './PageNavigation'
import { ARCHIVE_BASE, SERVER_MODE } from '../utils/serverMode'
import { makeSearchRestoreState, saveCurrentListState, withRestoreListParam } from '../utils/listState'
import { lockShopScroll } from './shop/shopModalScroll'
import { rememberShopReturn } from '../utils/shopUrl'
import { isEncoreOpen } from '../utils/encoreEvent'

const ArchiveLoginContext = createContext(null)

const titles = { music: '음악', kr: '한국 서버 음악', xyx: '중국 서버 음악', encore: '앙코르 상점', shop: '상점', home: '마이홈', repair: '게임 복구', feedback: '피드백', admin: '관리자 도구' }
const primary = [['music', Music2], ['shop', ShoppingBag], ['home', Home], ['repair', Wrench]]

function useNativeDialog() {
  const [blocked, setBlocked] = useState(false)
  useEffect(() => {
    const update = () => setBlocked(!!document.querySelector('dialog[open]'))
    update()
    const observer = new MutationObserver(update)
    observer.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['open'] })
    return () => observer.disconnect()
  }, [])
  return blocked
}

function NavigationItem({ section, active, onNavigate, children, className = '' }) {
  const { user, authLoaded, closeModal } = useStore(), navigate = useNavigate(), location = useLocation()
  const target = navigationTarget(section)
  const proceed = () => { closeModal(); onNavigate?.() }
  const follow = event => {
    proceed()
    if (!['kr', 'xyx'].includes(section) || section === SERVER_MODE || !ARCHIVE_BASE && !['music', 'feedback'].includes(archiveSection(location.pathname)) || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey || event.button !== 0) return
    event.preventDefault()
    const state = useStore.getState()
    saveCurrentListState(state)
    window.location.href = withRestoreListParam(target.href, makeSearchRestoreState(state))
  }
  const content = <>{children}</>
  if (section === 'home') return <span className="archive-navigation-anchor" data-tooltip={authLoaded && !user ? '로그인하세요' : undefined} tabIndex={authLoaded && !user ? 0 : undefined}><button className={className} type="button" aria-current={active ? 'page' : undefined} disabled={!authLoaded || !user} onClick={() => { proceed(); if (target.href) window.location.href = target.href; else navigate(target.to) }}>{content}</button></span>
  return target.href ? <a href={target.href} className={className} aria-current={active ? 'page' : undefined} onClick={follow}>{content}</a> : <Link to={target.to} className={className} aria-current={active ? 'page' : undefined} onClick={proceed}>{content}</Link>
}

export function ArchivePrimaryNavigation({ section, onNavigate, className = '' }) {
  return <nav className={`archive-primary-nav ${className}`} aria-label="주요 페이지">{primary.map(([key, Icon]) => <NavigationItem key={key} section={key} active={section === key || section === 'encore' && key === 'shop'} onNavigate={onNavigate} className="archive-primary-item"><Icon size={18} aria-hidden="true" /><span>{titles[key]}</span></NavigationItem>)}</nav>
}

function ArchiveAccount({ onNavigate }) {
  const { authLoaded, user, openLogin, openMyPage, openOnboarding, logout } = useStore()
  const location = useLocation(), customLogin = useContext(ArchiveLoginContext)
  const login = () => {
    onNavigate?.()
    if (customLogin) { customLogin(); return }
    if (/^\/(shop|myhome)(\/|$)/.test(location.pathname)) rememberShopReturn(location.pathname + location.search + location.hash)
    openLogin()
  }
  return <div className="archive-account">
    {user ? <><button className="archive-account-open user-chip-open" type="button" aria-label="마이페이지" data-tooltip={user.nickname || '마이페이지'} onClick={() => { onNavigate?.(); openMyPage() }}><span className="archive-account-avatar">{user.nickname?.[0] || <UserRound size={16} />}</span><span>{user.nickname || '내 계정'}<small>로그인됨</small></span></button><button type="button" className="archive-account-icon" aria-label="프로필 수정" data-tooltip="프로필 수정" onClick={() => { onNavigate?.(); openOnboarding() }}><Pencil size={15} /></button><button type="button" className="archive-account-icon" aria-label="로그아웃" data-tooltip="로그아웃" onClick={() => { onNavigate?.(); logout() }}><LogOut size={16} /></button></> : <button className="archive-login login-btn" disabled={!authLoaded} onClick={login}><LogIn size={17} />{authLoaded ? '로그인' : '계정 확인 중'}</button>}
  </div>
}

function ArchiveUtilities({ section, onNavigate, className = '' }) {
  const { adminLoaded, isAdmin } = useStore()
  return <nav className={className} aria-label="지원 메뉴">
    <NavigationItem section="feedback" active={section === 'feedback'} onNavigate={onNavigate} className="archive-footer-item">
      <MessageCircle size={17} aria-hidden="true" /><span>피드백</span>
    </NavigationItem>
    {adminLoaded && isAdmin && <NavigationItem section="admin" active={section === 'admin'} onNavigate={onNavigate} className="archive-footer-item">
      <ShieldCheck size={17} aria-hidden="true" /><span>관리자 도구</span>
    </NavigationItem>}
  </nav>
}

export function ArchiveSidebar({ children, className = '', inactive = false }) {
  const blocked = useNativeDialog()
  if (!children) return null
  return <aside className={`side archive-sidebar ${className}`} aria-label="사이트 탐색" aria-hidden={blocked || inactive || undefined} inert={blocked || inactive ? '' : undefined}><div className="archive-sidebar-context">{children}</div></aside>
}

export function ArchiveNavigation({ context, section: override, inactive = false }) {
  const location = useLocation(), section = override || archiveSection(location.pathname), [open, setOpen] = useState(false), dialog = useRef(null), opener = useRef(null), blocked = useNativeDialog()
  useEffect(() => { setOpen(false) }, [location.pathname, location.search])
  useLayoutEffect(() => {
    if (!open) return
    const node = dialog.current, release = lockShopScroll()
    node.showModal()
    const desktop = window.matchMedia('(min-width: 801px)')
    const onResize = () => { if (desktop.matches) setOpen(false) }
    desktop.addEventListener('change', onResize)
    return () => {
      desktop.removeEventListener('change', onResize)
      node.close()
      release()
      if (!desktop.matches) requestAnimationFrame(() => opener.current?.focus({ preventScroll: true }))
    }
  }, [open])
  const close = () => setOpen(false)
  const unavailable = blocked || inactive
  const showMenu = event => { opener.current = event.currentTarget; setOpen(true) }
  const music = section === 'music'
  return <>
    <header className="archive-mobile-header" aria-hidden={unavailable || undefined} inert={unavailable ? '' : undefined}>
      <button type="button" className="archive-menu-toggle" aria-label="전체 메뉴 열기" aria-haspopup="dialog" onClick={showMenu}><Menu size={21} /></button>
      <ArchiveBrand />
      <ArchivePrimaryNavigation section={section} className="archive-desktop-nav" />
      <ArchiveUtilities section={section} className="archive-desktop-utilities" />
      <div className="archive-mobile-account"><ArchiveAccount /></div>
    </header>
    {music && <div className="archive-music-bar" aria-hidden={unavailable || undefined} inert={unavailable ? '' : undefined}>
      <nav aria-label="음악 서버" className="archive-server-tabs">{['kr', 'xyx'].map(key =>
        <NavigationItem key={key} section={key} active={key === SERVER_MODE} className="archive-server" ><span aria-label={titles[key]}>{key === 'kr' ? '한국' : '중국'}</span></NavigationItem>)}</nav>
      <PageNavigation onNavigate={() => useStore.getState().closeModal()} />
    </div>}
    <div className="archive-mobile-bottom" aria-hidden={unavailable || undefined} inert={unavailable ? '' : undefined}><ArchivePrimaryNavigation section={section} /></div>
    <dialog ref={dialog} className="archive-menu-dialog" aria-label="전체 메뉴" onCancel={event => { event.preventDefault(); close() }} onClick={event => {
      const box = event.currentTarget.getBoundingClientRect()
      if (event.target === event.currentTarget && (event.clientX < box.left || event.clientX > box.right)) close()
    }}>{open && <>
      <div className="archive-menu-heading"><ArchiveBrand /><button aria-label="전체 메뉴 닫기" type="button" onClick={close}><X size={21} /></button></div>
      <ArchivePrimaryNavigation section={section} onNavigate={close} />
      {context && <div className="archive-menu-context" onClick={event => { if (event.target.closest('a,button')) close() }}>{context}</div>}
      <footer className="archive-navigation-footer"><ArchiveUtilities section={section} onNavigate={close} /><ArchiveAccount onNavigate={close} /></footer>
    </>}</dialog>
  </>

}

export function AdminToolsLayout({ children }) {
  const { authLoaded, adminLoaded, user, isAdmin } = useStore()
  const { pathname } = useLocation()
  const tabs = authLoaded && adminLoaded && user && isAdmin && <nav className="archive-shop-tabs" aria-label="관리자 도구 메뉴">
    {ADMIN_TOOLS.map(({ section, path, label }) => <NavigationItem key={section} section={section} active={pathname.replace(/\/$/, '') === path}>{label}</NavigationItem>)}
  </nav>
  return <ArchivePageLayout section="admin" headerTools={tabs}>{children}</ArchivePageLayout>
}

export function ArchivePageLayout({ children, context, section = 'shop', className = '', headerTools, inactive = false, onLogin }) {
  return <ArchiveLoginContext.Provider value={onLogin}><div className={`archive-page-layout ${className}`}><ArchiveSidebar inactive={inactive}>{context}</ArchiveSidebar><ArchiveNavigation section={section} context={context} inactive={inactive} /><div className="archive-page-content"><header className="archive-page-topbar shop-header" aria-hidden={inactive || undefined} inert={inactive ? '' : undefined}><div className="archive-breadcrumb"><a href={ARCHIVE_HOME_URL}>R2 ARCHIVE</a><ChevronRight size={14} /><span>{titles[section]}</span></div>{['shop', 'encore'].includes(section) && <nav className="archive-shop-tabs" aria-label="상점 종류"><NavigationItem section="shop" active={section === 'shop'}>아이템</NavigationItem>{isEncoreOpen() && <NavigationItem section="encore" active={section === 'encore'}>앙코르 상점</NavigationItem>}</nav>}<div className="shop-header-actions">{headerTools}</div></header>{children}</div></div></ArchiveLoginContext.Provider>
}
