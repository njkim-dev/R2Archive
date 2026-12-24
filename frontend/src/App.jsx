import { lazy, Suspense, useEffect, useRef, useState } from 'react'
import { Navigate, Routes, Route, useLocation, useNavigate } from 'react-router-dom'
import useStore from './store/useStore'
import { isXyxMode,ARCHIVE_BASE,archivePath } from './utils/serverMode'
import { clearRestoreListParam, readRestorableListState, shouldRestoreListState } from './utils/listState'
import { replaceCatalogHash, songCatalogHash } from './utils/catalogUrl'
import { categoryFromLevel } from './utils/helpers'
import { takeShopReturn } from './utils/shopUrl'
import HelpTour from './components/HelpTour'
import AnalyticsTracker from './components/AnalyticsTracker'
import SongsPage from './pages/SongsPage'
import PageMetadata from './components/PageMetadata'
import './styles/archive-backdrop.css'
import './styles/archive-navigation.css'
import './styles/music-navigation.css'
import { AdminToolsLayout, ArchiveNavigation, ArchivePageLayout } from './components/ArchiveNavigation'
import { archiveSection } from './utils/archiveNavigation'
import CreatePersonalCategoryModal, { takePendingCategoryCreate } from './components/CreatePersonalCategoryModal'
import SecurityNotice, { shouldOpenSecurityNotice } from './components/SecurityNotice'

const SongModal = lazy(() => import('./components/SongModal'))
const MyPageModal = lazy(() => import('./components/MyPageModal'))
const FeedbackModal = lazy(() => import('./components/FeedbackModal'))
const LoginModal = lazy(() => import('./components/LoginModal'))
const OnboardingModal = lazy(() => import('./components/OnboardingModal'))
const RemovedSongsPage = lazy(() => import('./pages/RemovedSongsPage'))
const PmangSongsPage = lazy(() => import('./pages/PmangSongsPage'))
const RankingsPage = lazy(() => import('./pages/RankingsPage'))
const GroupsPage = lazy(() => import('./pages/GroupsPage'))
const GroupDetailPage = lazy(() => import('./pages/GroupDetailPage'))
const PersonalCategoriesPage = lazy(() => import('./pages/PersonalCategoriesPage'))
const PersonalCategoryDetailPage = lazy(() => import('./pages/PersonalCategoryDetailPage'))
const PersonalCategorySubscribersPage = lazy(() => import('./pages/PersonalCategorySubscribersPage'))
const FeedbackPage = lazy(() => import('./pages/FeedbackPage'))
const AnalyticsPage = lazy(() => import('./pages/AnalyticsPage'))
const UpdateHistoryPage = lazy(() => import('./pages/UpdateHistoryPage'))
const GameRepairPage = lazy(() => import('./pages/GameRepairPage'))
const RepairAdminPage = lazy(() => import('./pages/RepairAdminPage'))
const ArchiveHomePage = lazy(() => import('./pages/ArchiveHomePage'))
const ShopPage = lazy(() => import('./pages/ShopPage'))
const ShopEncorePage = lazy(() => import('./pages/ShopEncorePage'))
const ShopAdminPage = lazy(() => import('./pages/ShopAdminPage'))
const MyHomePage=lazy(()=>import('./pages/MyHomePage'))
const ShortLinkPage = lazy(() => import('./pages/ShortLinkPage'))

function Dialogs() {
  const modalOpen = useStore(state => state.modalOpen)
  const myPageOpen = useStore(state => state.myPageOpen)
  const feedbackOpen = useStore(state => state.feedbackOpen)
  const loginOpen = useStore(state => state.loginOpen)
  const onboardingOpen = useStore(state => state.onboardingOpen)
  return (
    <>
      {modalOpen && <Suspense fallback={null}><SongModal /></Suspense>}
      {myPageOpen && <Suspense fallback={null}><MyPageModal /></Suspense>}
      {feedbackOpen && <Suspense fallback={null}><FeedbackModal /></Suspense>}
      {loginOpen && <Suspense fallback={null}><LoginModal /></Suspense>}
      {onboardingOpen && <Suspense fallback={null}><OnboardingModal /></Suspense>}
    </>
  )
}

function CloseModalOnCataloglessRoutes() {
  const location = useLocation()

  useEffect(() => {
    const path = location.pathname
    const shouldClose =
      path === '/feedback' ||
      path === '/analytics' ||
      path.startsWith('/shop') ||
      path.startsWith('/myhome') ||
      path.startsWith('/short/') ||
      path.startsWith('/game-repair') ||
      path === '/groups' ||
      path.startsWith('/groups/') ||
      ((path === '/personal-categories' || path.startsWith('/personal-categories/')) && !location.state?.keepCatalogOpen)

    if (shouldClose) {
      const { modalOpen, closeModal } = useStore.getState()
      if (modalOpen) closeModal()
    }
  }, [location.pathname])

  return null
}

function SyncCatalogUrl() {
  const location = useLocation()
  const modalOpen = useStore(s => s.modalOpen)
  const songId = useStore(s => s.modalSong?.id)
  const preservePath = useStore(s => s.modalPreservePath)

  useEffect(() => {
    if (!modalOpen || !songId) return
    useStore.getState().setModalReturnUrl(archivePath(`${location.pathname}${location.search}` || '/'))
    replaceCatalogHash(songCatalogHash(songId), preservePath ? location.pathname : '/', preservePath ? location.search : '')
  }, [modalOpen, songId, preservePath, location.pathname, location.search])

  return null
}

function openSongFromHash(song) {
  const { setCategoryDirect, openModal } = useStore.getState()
  setCategoryDirect(categoryFromLevel(song.level))
  openModal(song)
}

export default function App() {
  const navigate = useNavigate()
  const appLocation = useLocation()
  const [securityNoticeMode, setSecurityNoticeMode] = useState(() => shouldOpenSecurityNotice() ? 'unread' : null)
  const songs = useStore(state => state.songs)
  const user = useStore(state => state.user)
  const { loadCatalog, refreshUser, openOnboarding, restoreListState } = useStore.getState()
  const authStarted = useRef(false)
  const xyxMode = isXyxMode()
  const portalHost = window.location.hostname === 'r2archive.com'&&!ARCHIVE_BASE
  const navigationVisible = !appLocation.pathname.startsWith('/short/')
  const standaloneNavigation = ['shop', 'encore', 'admin', 'home', 'repair'].includes(archiveSection(appLocation.pathname))

  useEffect(() => {
    if (authStarted.current) return
    authStarted.current = true
    refreshUser()
  }, [refreshUser])

  useEffect(() => {
    if (!user) return
    if (!user.onboarded) openOnboarding()
  }, [user, openOnboarding])

  useEffect(() => {
    if (!user?.onboarded) return
    const source = takePendingCategoryCreate()
    if (source) useStore.getState().openCategoryCreate(source)
  }, [user?.id, user?.onboarded])

  useEffect(() => {
    const params = new URLSearchParams(location.search)
    if (params.get('auth')) {
      const fail = params.get('auth') === 'fail'
      if (fail) alert(`로그인 실패: ${params.get('reason') || '알 수 없는 오류'}`)
      const cleaned = location.pathname + location.hash
      history.replaceState(null, '', cleaned)
      const shopReturn = takeShopReturn()
      if (!fail && shopReturn) navigate(shopReturn, { replace: true })
    }
  }, [])  // eslint-disable-line

  // 곡 상세 해시는 현재 페이지와 무관하게 모달을 연다.
  useEffect(() => {
    const openFromHash = () => {
      const match = location.hash.match(/^#song=(\d+)$/)
      if (!match) return
      const id = parseInt(match[1], 10)
      if (songs.length === 0) return
      const song = songs.find(x => x.id === id)
      if (!song) { alert('존재하지 않는 곡입니다. URL을 확인해주세요.'); return }
      const { modalOpen, modalSong, closeModal } = useStore.getState()
      if (modalOpen && modalSong?.id === id) return
      // 열린 모달의 곡을 바꿀 때 상세 조회를 다시 시작한다.
      if (modalOpen) {
        closeModal()
        setTimeout(() => openSongFromHash(song), 150)
      } else {
        openSongFromHash(song)
      }
    }
    openFromHash()
    window.addEventListener('hashchange', openFromHash)
    return () => window.removeEventListener('hashchange', openFromHash)
  }, [songs])

  useEffect(() => {
    if (portalHost || standaloneNavigation || appLocation.pathname.startsWith('/short/') || appLocation.pathname === '/updates') return
    let cancelled = false
    loadCatalog().then(success => {
      if (!success || cancelled) return
      const match = location.hash.match(/^#song=(\d+)$/)
      if (shouldRestoreListState()) {
        if (!match) {
          const saved = readRestorableListState()
          if (saved) restoreListState(saved)
        }
        clearRestoreListParam()
      }
    })
    return () => { cancelled = true }
  }, [loadCatalog, restoreListState, appLocation.pathname, standaloneNavigation, portalHost])

  return (
    <>
      {!(portalHost && appLocation.pathname === '/') && <div className="archive-backdrop" aria-hidden="true" />}
      <PageMetadata />
      <SyncCatalogUrl />
      <CloseModalOnCataloglessRoutes />
      <AnalyticsTracker />
      <div className={navigationVisible ? `archive-app${xyxMode ? ' archive-xyx' : ''}` : 'archive-root'}>
      {navigationVisible && !standaloneNavigation && <ArchiveNavigation section={portalHost && appLocation.pathname === '/' ? 'portal' : undefined} />}
      <Suspense fallback={null}>
        <Routes>
          <Route path="/" element={portalHost ? <ArchiveHomePage onOpenSecurityNotice={() => setSecurityNoticeMode('all')} /> : <SongsPage />} />
          {!xyxMode && <Route path="/shop" element={<ShopPage />} />}
          {!xyxMode && <Route path="/shop/encore" element={<ShopEncorePage />} />}
          {!xyxMode && <Route path="/shop/admin" element={<AdminToolsLayout><ShopAdminPage /></AdminToolsLayout>} />}
          <Route path="/short/:code" element={<ShortLinkPage />} />
          <Route path="/myhome" element={<MyHomePage/>}/>
          <Route path="/myhome/characters/all" element={<ShopPage allCharacters/>}/>
          <Route path="/myhome/characters/:characterId" element={<ShopPage/>}/>
          <Route path="/myhome/partners/:characterId" element={<ShopPage partnerHome/>}/>
          <Route path="/myhome/:handle" element={<ShopPage />} />
          <Route path="/removed-songs" element={<RemovedSongsPage />} />
          {!xyxMode && <Route path="/pmang-songs" element={<PmangSongsPage />} />}
          {!xyxMode && <Route path="/rankings" element={<RankingsPage />} />}
          {!xyxMode && <Route path="/rankings/:nickname" element={<RankingsPage />} />}
          {!xyxMode && <Route path="/achievements" element={<RankingsPage />} />}
          {!xyxMode && <Route path="/achievements/:nickname" element={<RankingsPage />} />}
          {!xyxMode && <Route path="/groups" element={<GroupsPage />} />}
          {!xyxMode && <Route path="/groups/:gid" element={<GroupDetailPage />} />}
          <Route path="/personal-categories" element={<PersonalCategoriesPage />} />
          <Route path="/personal-categories/:code/subscribers" element={<PersonalCategorySubscribersPage />} />
          <Route path="/personal-categories/:code" element={<PersonalCategoryDetailPage />} />
          {!xyxMode && <Route path="/feedback" element={<FeedbackPage />} />}
          {!xyxMode && <Route path="/updates" element={<UpdateHistoryPage />} />}
          {!xyxMode && <Route path="/game-repair" element={<ArchivePageLayout section="repair"><GameRepairPage /></ArchivePageLayout>} />}
          <Route path="/game-repair/admin" element={<AdminToolsLayout><RepairAdminPage /></AdminToolsLayout>} />
          <Route path="/analytics" element={<AdminToolsLayout><AnalyticsPage /></AdminToolsLayout>} />
          <Route path="*" element={<Navigate to="/" replace />} />
        </Routes>
      </Suspense>
      </div>
      <Dialogs />
      <CreatePersonalCategoryModal />
      <HelpTour />
      {securityNoticeMode && <SecurityNotice showAll={securityNoticeMode === 'all'} onClose={() => setSecurityNoticeMode(null)} />}
    </>
  )
}
