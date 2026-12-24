import { create } from 'zustand'
import { getAuthMe, getAdminStatus, logoutApi, getMyFlags, addFavorite, removeFavorite, getMyPmangFavorites, addPmangFavorite, removePmangFavorite, getPmangYoutubeCandidates, getSongs, getMeta, getPersonalCategoryFilters } from '../api/client'
import { replaceCatalogHash, songCatalogHash } from '../utils/catalogUrl'
import { SERVER_MODE, isXyxMode,archivePath } from '../utils/serverMode'
import { allowedQuickFilter, normalizeDetailedFilters } from '../utils/catalogFilters'

const SHOW_ORIGINAL_BPM_KEY = 'r2b_show_original_bpm'
const SHOW_MY_PERCEIVED_KEY = 'r2b_show_my_perceived'
const SHOW_SONG_CATEGORIES_KEY = 'r2b_show_song_categories'

try {
  localStorage.removeItem(`r2b:detailed-filters:v1:${SERVER_MODE}`)
  localStorage.removeItem('r2b_show_removed_songs')
} catch {}

function readShowOriginalBpm() {
  try {
    return localStorage.getItem(SHOW_ORIGINAL_BPM_KEY) === '1'
  } catch {
    return false
  }
}

function readShowMyPerceived() {
  try {
    return localStorage.getItem(SHOW_MY_PERCEIVED_KEY) === '1'
  } catch {
    return false
  }
}

function readShowSongCategories() {
  try {
    return localStorage.getItem(SHOW_SONG_CATEGORIES_KEY) === '1'
  } catch {
    return false
  }
}

function adjustFavoriteCount(rows, id, delta) {
  return rows.map(row => row.id === id
    ? { ...row, favorite_count: Math.max(0, (row.favorite_count ?? 0) + delta) }
    : row)
}

let catalogRequest = null

const useStore = create((set, get) => ({
  user: null,
  authLoaded: false,
  // 관리자 여부는 별도 API로 조회해 일반 세션 응답에서 숨긴다.
  isAdmin: false,
  adminLoaded: false,
  refreshUser: async () => {
    const initial = !get().authLoaded
    try {
      const { user } = await getAuthMe()
      if (user?.provider) {
        try { localStorage.setItem('r2b_last_provider', user.provider) } catch {}
      }
      set({ user: user || null, authLoaded: true, adminLoaded: !user })
      if (!initial || (!catalogRequest && !get().personalCategoryFiltersLoaded)) {
        get().refreshPersonalCategoryFilters()
      }
      if (user) {
        get().refreshFlags()
        get().refreshPmangFavorites()
        getAdminStatus().then(d => {
          const isAdmin = !!d.is_admin
          set({ isAdmin, adminLoaded: true })
          if (isAdmin) get().refreshPmangYoutubeCandidates()
          else set({ pmangYoutubeCandidates: [] })
        }).catch(() => set({ isAdmin: false, adminLoaded: true, pmangYoutubeCandidates: [] }))
      } else {
        set({ favorites: new Set(), played: new Set(), playedAll: new Set(), pmangFavorites: new Set(), flagFavorite: false, flagMyPlayed: false, isAdmin: false, adminLoaded: true, pmangYoutubeCandidates: [] })
      }
    } catch {
      set({ user: null, authLoaded: true, favorites: new Set(), played: new Set(), playedAll: new Set(), pmangFavorites: new Set(), flagFavorite: false, flagMyPlayed: false, isAdmin: false, adminLoaded: true, pmangYoutubeCandidates: [] })
      if (!initial || (!catalogRequest && !get().personalCategoryFiltersLoaded)) {
        get().refreshPersonalCategoryFilters()
      }
    }
  },
  setUser: (user) => set({ user }),
  logout: async () => {
    try { await logoutApi() } catch {}
    set({ user: null, favorites: new Set(), played: new Set(), playedAll: new Set(), pmangFavorites: new Set(), flagFavorite: false, flagMyPlayed: false, isAdmin: false, adminLoaded: true, pmangYoutubeCandidates: [] })
    get().refreshPersonalCategoryFilters()
  },

  favorites: new Set(),
  played: new Set(),
  // 카테고리 필터에서는 동일 곡의 다른 난이도도 재생한 곡으로 취급한다.
  playedAll: new Set(),
  refreshFlags: async () => {
    try {
      const data = await getMyFlags()
      set({
        favorites: new Set(data.favorites || []),
        played: new Set(data.played || []),
        playedAll: new Set(data.played_all || data.played || []),
      })
    } catch {
      set({ favorites: new Set(), played: new Set(), playedAll: new Set() })
    }
  },
  toggleFavorite: async (songId) => {
    const { favorites, user } = get()
    if (!user) return
    const next = new Set(favorites)
    const wasFav = next.has(songId)
    if (wasFav) next.delete(songId); else next.add(songId)
    set(s => ({ favorites: next, songs: adjustFavoriteCount(s.songs, songId, wasFav ? -1 : 1) }))
    try {
      if (wasFav) await removeFavorite(songId)
      else await addFavorite(songId)
    } catch {
      if (get().user?.id !== user.id) return
      const rolled = new Set(get().favorites)
      if (wasFav) rolled.add(songId); else rolled.delete(songId)
      set(s => ({ favorites: rolled, songs: adjustFavoriteCount(s.songs, songId, wasFav ? 1 : -1) }))
      alert('즐겨찾기 변경에 실패했어요')
    }
  },

  // 피망곡은 별도 ID 공간을 사용한다.
  pmangFavorites: new Set(),
  pmangSongs: [],
  setPmangSongs: (pmangSongs) => set({ pmangSongs }),
  refreshPmangFavorites: async () => {
    try {
      const data = await getMyPmangFavorites()
      set({ pmangFavorites: new Set(data.favorites || []) })
    } catch {
      set({ pmangFavorites: new Set() })
    }
  },
  togglePmangFavorite: async (songId) => {
    const { pmangFavorites, user } = get()
    if (!user) return
    const next = new Set(pmangFavorites)
    const wasFav = next.has(songId)
    if (wasFav) next.delete(songId); else next.add(songId)
    set(s => ({ pmangFavorites: next, pmangSongs: adjustFavoriteCount(s.pmangSongs, songId, wasFav ? -1 : 1) }))
    try {
      if (wasFav) await removePmangFavorite(songId)
      else await addPmangFavorite(songId)
    } catch {
      if (get().user?.id !== user.id) return
      const rolled = new Set(get().pmangFavorites)
      if (wasFav) rolled.add(songId); else rolled.delete(songId)
      set(s => ({ pmangFavorites: rolled, pmangSongs: adjustFavoriteCount(s.pmangSongs, songId, wasFav ? 1 : -1) }))
      alert('즐겨찾기 변경에 실패했어요')
    }
  },

  pmangYoutubeCandidates: [],
  refreshPmangYoutubeCandidates: async () => {
    try {
      const data = await getPmangYoutubeCandidates('pending')
      set({ pmangYoutubeCandidates: (data || []).map(x => ({ ...x, youtube_candidate: true })) })
    } catch {
      set({ pmangYoutubeCandidates: [] })
    }
  },
  markPlayed: (songId) => set(s => {
    if (!s.user) return {}
    if (s.played.has(songId)) return {}
    const next = new Set(s.played); next.add(songId)
    // 다른 난이도로 전환해도 재생한 곡으로 바로 표시한다.
    const song = s.songs.find(x => x.id === songId)
    const nextAll = new Set(s.playedAll || s.played)
    nextAll.add(songId)
    if (song) {
      s.songs.forEach(x => {
        if (x.name === song.name && x.artist === song.artist) nextAll.add(x.id)
      })
    }
    return { played: next, playedAll: nextAll }
  }),

  onboardingOpen: false,
  openOnboarding: () => set({ onboardingOpen: true }),
  closeOnboarding: () => set({ onboardingOpen: false }),


  songs: [],
  meta: null,
  personalCategoryFilters: [],
  personalCategoryFiltersLoaded: false,
  refreshPersonalCategoryFilters: async () => {
    try {
      const data = await getPersonalCategoryFilters()
      const personalCategoryFilters = Array.isArray(data) ? data : []
      set(state => ({
        personalCategoryFilters,
        personalCategoryFiltersLoaded: true,
        personalCategoryId: state.personalCategoryId != null && !personalCategoryFilters.some(category => Number(category.id) === Number(state.personalCategoryId))
          ? null
          : state.personalCategoryId,
      }))
      return personalCategoryFilters
    } catch {
      set({ personalCategoryFilters: [], personalCategoryFiltersLoaded: true, personalCategoryId: null })
      return []
    }
  },
  loading: true,
  error: null,
  loadCatalog: () => {
    const includeRemoved = get().removedMode !== 'exclude'
    if (catalogRequest?.includeRemoved === includeRemoved) return catalogRequest.promise
    const promise = get().fetchCatalog(includeRemoved).finally(() => {
      if (catalogRequest?.promise === promise) catalogRequest = null
    })
    catalogRequest = { includeRemoved, promise }
    return promise
  },
  fetchCatalog: async includeRemoved => {
    const initial = !get().meta
    if (initial) set({ loading: true, error: null })
    try {
      const [songs, meta, personalCategoryFilters] = await Promise.all([
        getSongs(includeRemoved),
        getMeta(),
        getPersonalCategoryFilters().catch(() => []),
      ])
      if ((get().removedMode !== 'exclude') !== includeRemoved) return initial ? get().loadCatalog() : false
      const filters = normalizeDetailedFilters(get(), meta)
      if (filters.personalCategoryId != null && !personalCategoryFilters.some(category => Number(category.id) === filters.personalCategoryId)) {
        filters.personalCategoryId = null
      }
      set({
        songs,
        meta,
        ...filters,
        personalCategoryFilters,
        personalCategoryFiltersLoaded: true,
        loading: false,
        error: null,
      })
      return true
    } catch (err) {
      if (!initial) return false
      if ((get().removedMode !== 'exclude') !== includeRemoved) return get().loadCatalog()
      const detail = err?.response?.data?.detail
      set({
        loading: false,
        error: typeof detail === 'string' ? detail : '곡 목록을 불러오지 못했습니다.',
      })
      return false
    }
  },

  search: '',
  searchMode: 'both',
  excludeSearch: false,
  showOriginalBpm: readShowOriginalBpm(),
  showMyPerceived: readShowMyPerceived(),
  showSongCategories: readShowSongCategories(),
  perceivedRevision: 0,
  levelMin: null,
  levelMax: null,
  bpmMin: null,
  bpmMax: null,
  category: 'sun',
  personalCategoryId: null,
  quick: 'all',
  flagNew: false,
  flagVariants: false,
  flagFavorite: false,
  flagMyPlayed: false,
  artists: new Set(),
  sort: { key: null, dir: 'desc' },
  aiMode: 'show',
  listenOnly: false,
  removedMode: 'exclude',

  mobileSheetOpen: false,
  mobileSheetFocus: null,
  openMobileSheet: (focusSection = null) => set({
    mobileSheetOpen: true,
    mobileSheetFocus: typeof focusSection === 'string' ? focusSection : null,
  }),
  closeMobileSheet: () => set({ mobileSheetOpen: false, mobileSheetFocus: null }),
  applyDetailedFilters: (filters, { close = true } = {}) => {
    const state = get()
    const next = normalizeDetailedFilters(filters, state.meta)
    next.quick = allowedQuickFilter(next.quick, { xyxMode: isXyxMode(), isAdmin: state.isAdmin, user: state.user })
    if (isXyxMode()) next.removedMode = 'exclude'
    const previousMode = state.removedMode
    set({
      ...next,
      mobileSheetOpen: close ? false : state.mobileSheetOpen,
      mobileSheetFocus: close ? null : state.mobileSheetFocus,
    })

    const includeRemoved = next.removedMode !== 'exclude'
    if (includeRemoved === (previousMode !== 'exclude')) return
    getSongs(includeRemoved).then(songs => {
      if ((get().removedMode !== 'exclude') === includeRemoved) set({ songs })
    }).catch(() => {
      if ((get().removedMode !== 'exclude') !== includeRemoved) return
      set({ removedMode: previousMode })
      alert('삭제된 곡 목록을 불러오지 못했습니다.')
    })
  },

  modalSong: null,
  modalOpen: false,
  modalReturnUrl: null,
  modalPreservePath: false,

  feedbackSong: null,
  feedbackOpen: false,

  loginOpen: false,
  loginReturnTo: null,
  categoryCreateOpen: false,
  categoryCreateSource: null,

  setSongs: (songs) => set({ songs }),
  updateSongPerceived: (songId, avg, votes) => set(s => ({
    perceivedRevision: s.perceivedRevision + 1,
    songs: s.songs.map(x => x.id === songId
      ? { ...x, user_level_avg: avg, user_level_votes: votes }
      : x),
  })),
  setMeta: (meta) => set({ meta }),
  initFromMeta: (meta) => set(s => ({
    meta,
    ...normalizeDetailedFilters(s, meta),
  })),
  restoreListState: (saved) => set(s => {
    if (!saved || typeof saved !== 'object') return {}
    return {
      ...normalizeDetailedFilters({ ...s, ...saved }, s.meta),
      search: typeof saved.search === 'string' ? saved.search : s.search,
      searchMode: ['both', 'name', 'artist'].includes(saved.searchMode) ? saved.searchMode : s.searchMode,
      excludeSearch: !!saved.excludeSearch && typeof saved.search === 'string' && !!saved.search.trim(),
    }
  }),
  setLoading: (loading) => set({ loading }),
  setError: (error) => set({ error }),

  setSearch: (search) => set({ search, ...(!search.trim() && { excludeSearch: false }) }),
  setSearchMode: (searchMode) => set({ searchMode }),
  setExcludeSearch: (excludeSearch) => set({ excludeSearch: !!excludeSearch }),
  setShowOriginalBpm: (showOriginalBpm) => {
    const next = !!showOriginalBpm
    try {
      if (next) localStorage.setItem(SHOW_ORIGINAL_BPM_KEY, '1')
      else localStorage.removeItem(SHOW_ORIGINAL_BPM_KEY)
    } catch {}
    set({ showOriginalBpm: next })
  },
  setShowMyPerceived: (showMyPerceived) => {
    const next = !!showMyPerceived
    try {
      if (next) localStorage.setItem(SHOW_MY_PERCEIVED_KEY, '1')
      else localStorage.removeItem(SHOW_MY_PERCEIVED_KEY)
    } catch {}
    set({ showMyPerceived: next })
  },
  setShowSongCategories: (showSongCategories) => {
    const next = !!showSongCategories
    try {
      if (next) localStorage.setItem(SHOW_SONG_CATEGORIES_KEY, '1')
      else localStorage.removeItem(SHOW_SONG_CATEGORIES_KEY)
    } catch {}
    set({ showSongCategories: next })
  },
  setLevelMin: (v) => set({ levelMin: v, category: null }),
  setLevelMax: (v) => set({ levelMax: v, category: null }),
  setBpmMin: (v) => set({ bpmMin: v }),
  setBpmMax: (v) => set({ bpmMax: v }),

  setCategory: (cat) => set(s => ({
    category: s.category === cat ? null : cat,
    levelMin: s.meta?.level_min,
    levelMax: s.meta?.level_max,
  })),
  setCategoryDirect: (cat) => set(s => ({
    category: cat === 'star' || cat === 'moon' || cat === 'sun' ? cat : null,
    levelMin: s.meta?.level_min,
    levelMax: s.meta?.level_max,
  })),

  setQuick: (quick) => set({ quick, flagNew: false, flagVariants: false, flagFavorite: false, flagMyPlayed: false }),
  setPersonalCategoryId: (personalCategoryId) => set({
    personalCategoryId: Number.isInteger(Number(personalCategoryId)) && Number(personalCategoryId) > 0
      ? Number(personalCategoryId)
      : null,
  }),
  setAiMode: (aiMode) => set({ aiMode: ['show', 'hide', 'only'].includes(aiMode) ? aiMode : 'show' }),
  setListenOnly: (listenOnly) => set({ listenOnly: !!listenOnly }),
  toggleFlagNew: () => set(s => ({ flagNew: !s.flagNew })),
  toggleFlagVariants: () => set(s => ({ flagVariants: !s.flagVariants })),
  toggleFlagFavorite: () => set(s => ({ flagFavorite: !s.flagFavorite })),
  toggleFlagMyPlayed: () => set(s => ({ flagMyPlayed: !s.flagMyPlayed })),
  setFlagNew: (v) => set({ flagNew: !!v }),
  setFlagVariants: (v) => set({ flagVariants: !!v }),
  setFlagFavorite: (v) => set({ flagFavorite: !!v }),
  setFlagMyPlayed: (v) => set({ flagMyPlayed: !!v }),

  toggleArtist: (artist) => set(s => {
    const next = new Set(s.artists)
    if (next.has(artist)) next.delete(artist)
    else next.add(artist)
    return { artists: next }
  }),
  clearArtists: () => set({ artists: new Set() }),

  setSort: (key) => set(s => ({
    sort: s.sort.key === key
      ? { key, dir: s.sort.dir === 'asc' ? 'desc' : 'asc' }
      : { key, dir: ['name', 'artist'].includes(key) ? 'asc' : 'desc' },
  })),
  setSortDirect: (sort) => set({ sort }),

  clearAllFilters: () => set(s => ({
    search: '', excludeSearch: false, levelMin: s.meta?.level_min, levelMax: s.meta?.level_max,
    bpmMin: s.meta?.bpm_min, bpmMax: s.meta?.bpm_max,
    category: null, quick: 'all', artists: new Set(),
    personalCategoryId: null,
    aiMode: 'show', listenOnly: false,
    flagNew: false, flagVariants: false, flagFavorite: false, flagMyPlayed: false,
  })),
  clearAllFiltersMobile: () => set(s => ({
    search: '', excludeSearch: false, levelMin: s.meta?.level_min, levelMax: s.meta?.level_max,
    bpmMin: s.meta?.bpm_min, bpmMax: s.meta?.bpm_max,
    category: null, quick: 'all', artists: new Set(),
    personalCategoryId: null,
    aiMode: 'show', listenOnly: false,
    flagNew: false, flagVariants: false, flagFavorite: false, flagMyPlayed: false,
  })),

  openModal: (song, { preservePath = false } = {}) => {
    const state = get()
    const modalReturnUrl = state.modalOpen
      ? state.modalReturnUrl
      : `${window.location.pathname}${window.location.search}`
    const pathname = preservePath ? window.location.pathname : archivePath('/')
    const search = preservePath ? window.location.search : ''
    if (song?.id) replaceCatalogHash(songCatalogHash(song.id), pathname, search)
    set({ modalSong: song, modalOpen: true, modalReturnUrl: modalReturnUrl || archivePath('/'), modalPreservePath: preservePath })
  },
  closeModal: () => {
    const { modalReturnUrl } = get()
    if (/^#song=\d+$/.test(window.location.hash)) {
      window.history.replaceState(window.history.state, '', modalReturnUrl || archivePath('/'))
    }
    set({ modalOpen: false, modalSong: null, modalReturnUrl: null, modalPreservePath: false })
  },
  setModalReturnUrl: (url) => set({ modalReturnUrl: url || '/' }),
  updateModalSong: (song) => set({ modalSong: song }),

  openFeedback: (song) => set({ feedbackSong: song, feedbackOpen: true }),
  closeFeedback: () => set({ feedbackOpen: false, feedbackSong: null }),

  openLogin: (returnTo) => set({ loginOpen: true, loginReturnTo: typeof returnTo === 'string' ? returnTo : null }),
  closeLogin: () => set({ loginOpen: false, loginReturnTo: null }),

  openCategoryCreate: (source = 'directory') => set({ categoryCreateOpen: true, categoryCreateSource: source }),
  closeCategoryCreate: () => set({ categoryCreateOpen: false, categoryCreateSource: null }),

  myPageOpen: false,
  openMyPage: () => set({ myPageOpen: true }),
  closeMyPage: () => set({ myPageOpen: false }),
}))

export default useStore
