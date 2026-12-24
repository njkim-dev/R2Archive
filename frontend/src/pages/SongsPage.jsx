import { useEffect, useMemo, useState } from 'react'
import { useShallow } from 'zustand/react/shallow'
import useStore from '../store/useStore'
import { filterSongs, sortSongs } from '../utils/helpers'
import Sidebar from '../components/Sidebar'
import TopBar from '../components/TopBar'
import FilterBar from '../components/FilterBar'
import SongsTable from '../components/SongsTable'
import MobileHeader from '../components/MobileHeader'
import DetailedFilters from '../components/DetailedFilters'
import { allowedQuickFilter, selectedPersonalCategorySongIds } from '../utils/catalogFilters'
import { useMobile } from '../hooks/useMobile'
import { useMyPerceivedLevels } from '../hooks/useMyPerceivedLevels'
import { isXyxMode } from '../utils/serverMode'
import { getSongs } from '../api/client'

let removedSongLookupPromise = null
const difficultyNames = { star: '별', moon: '달', sun: '해' }

function loadRemovedSongLookup() {
  if (!removedSongLookupPromise) {
    removedSongLookupPromise = getSongs(true)
      .then(items => items.filter(song => song.is_removed))
      .catch(error => {
        removedSongLookupPromise = null
        throw error
      })
  }
  return removedSongLookupPromise
}

function distinctSongCount(items) {
  const keys = new Set()
  for (const song of items) {
    keys.add(`${(song.name || '').trim().toLowerCase()}::${(song.artist || '').trim().toLowerCase()}`)
  }
  return keys.size
}

function CatalogLoadingState({ isMobile }) {
  const count = isMobile ? 7 : 10
  return (
    <div className={`catalog-loading${isMobile ? ' mobile' : ''}`} role="status" aria-live="polite" aria-busy="true">
      <span className="sr-only">곡 목록을 불러오는 중입니다.</span>
      <div className="catalog-loading-label" aria-hidden="true">곡 목록을 불러오는 중입니다</div>
      <div className="catalog-skeleton-list" aria-hidden="true">
        {Array.from({ length: count }, (_, index) => (
          <div className="catalog-skeleton-row" key={index}>
            <span className="catalog-skeleton-thumb" />
            <span className="catalog-skeleton-lines"><i /><i /></span>
            <span className="catalog-skeleton-value" />
          </div>
        ))}
      </div>
    </div>
  )
}

function CatalogErrorState({ message, onRetry, isMobile }) {
  return (
    <div className={`catalog-error${isMobile ? ' mobile' : ''}`} role="alert">
      <div className="catalog-error-icon" aria-hidden="true">!</div>
      <h2>곡 목록을 불러오지 못했습니다</h2>
      <p>{message}</p>
      <button type="button" onClick={onRetry}>다시 시도</button>
    </div>
  )
}

export default function SongsPage() {
  const isMobile = useMobile(isXyxMode() ? 1100 : 768)
  const [originalBpmAvailable, setOriginalBpmAvailable] = useState(false)
  const [removedSearchSongs, setRemovedSearchSongs] = useState(null)
  const { setCategoryDirect, setQuick, openMobileSheet, loadCatalog } = useStore.getState()
  const {
    songs, search, searchMode, excludeSearch, levelMin, levelMax, bpmMin, bpmMax,
    category, quick, flagNew, flagVariants, flagFavorite, flagMyPlayed,
    artists, sort, favorites, played, playedAll, aiMode, listenOnly, removedMode,
    personalCategoryId, personalCategoryFilters,
    meta, isAdmin, modalOpen, loading, error, showMyPerceived,
    authLoaded, adminLoaded, user,
  } = useStore(useShallow(s => ({
    songs: s.songs, search: s.search, searchMode: s.searchMode, excludeSearch: s.excludeSearch,
    levelMin: s.levelMin, levelMax: s.levelMax, bpmMin: s.bpmMin, bpmMax: s.bpmMax,
    category: s.category, quick: s.quick, flagNew: s.flagNew, flagVariants: s.flagVariants,
    flagFavorite: s.flagFavorite, flagMyPlayed: s.flagMyPlayed, artists: s.artists, sort: s.sort,
    favorites: s.favorites, played: s.played, playedAll: s.playedAll, aiMode: s.aiMode,
    listenOnly: s.listenOnly, removedMode: s.removedMode, personalCategoryId: s.personalCategoryId,
    personalCategoryFilters: s.personalCategoryFilters, meta: s.meta, isAdmin: s.isAdmin,
    modalOpen: s.modalOpen, loading: s.loading, error: s.error, showMyPerceived: s.showMyPerceived,
    authLoaded: s.authLoaded, adminLoaded: s.adminLoaded, user: s.user,
  })))
  const effectiveExcludeSearch = !isMobile && excludeSearch
  const myPerceived = useMyPerceivedLevels(!isMobile && !isXyxMode() && showMyPerceived)
  const personalCategorySongIds = useMemo(
    () => selectedPersonalCategorySongIds(personalCategoryFilters, personalCategoryId),
    [personalCategoryFilters, personalCategoryId],
  )

  useEffect(() => {
    if (!authLoaded || !adminLoaded) return
    const allowed = allowedQuickFilter(quick, { xyxMode: isXyxMode(), isAdmin, user })
    if (allowed !== quick) setQuick(allowed)
  }, [quick, isAdmin, user, authLoaded, adminLoaded, setQuick])

  const filtered = useMemo(() => {
    // 카테고리 안에서는 다른 난이도에서 재생한 동일 곡도 포함한다.
    const playedForFilter = category ? playedAll : played
    const { exact, fuzzy } = filterSongs(songs, {
      search, searchMode, excludeSearch: effectiveExcludeSearch, levelMin, levelMax, bpmMin, bpmMax,
      category, quick, flagNew, flagVariants, flagFavorite, flagMyPlayed,
      artists, favorites, played: playedForFilter, aiMode, listenOnly,
      removedMode,
      personalCategoryId, personalCategorySongIds,
    })
    const effectiveSort = quick === 'popular' ? { key: 'play_count', dir: 'desc' } : sort
    return { exact: sortSongs(exact, effectiveSort, myPerceived.levels), fuzzy: sortSongs(fuzzy, effectiveSort, myPerceived.levels) }
  }, [songs, search, searchMode, effectiveExcludeSearch, levelMin, levelMax, bpmMin, bpmMax, category, quick, flagNew, flagVariants, flagFavorite, flagMyPlayed, artists, sort, favorites, played, playedAll, myPerceived.levels, aiMode, listenOnly, removedMode, personalCategoryId, personalCategorySongIds])

  const totalFiltered = filtered.exact.length + filtered.fuzzy.length
  const hasLevelRange = meta && (levelMin !== meta.level_min || levelMax !== meta.level_max)
  const difficulty = difficultyNames[category] || (hasLevelRange ? `Lv ${levelMin}–${levelMax}` : '전체 난이도')
  const searchScope = (
    <span className="catalog-search-scope" id="catalog-search-scope">
      <strong>{difficulty}</strong>
      <span> · {loading ? '불러오는 중…' : error ? '불러오기 실패' : `${totalFiltered.toLocaleString()} / ${songs.length.toLocaleString()}곡`}</span>
    </span>
  )
  const clearDifficulty = category || hasLevelRange ? () => setCategoryDirect(null) : undefined

  useEffect(() => {
    if (isXyxMode() || effectiveExcludeSearch || removedMode !== 'exclude' || !search.trim() || removedSearchSongs) return
    let cancelled = false
    const timer = window.setTimeout(() => {
      loadRemovedSongLookup()
        .then(items => { if (!cancelled) setRemovedSearchSongs(items) })
        .catch(() => {})
    }, 200)
    return () => {
      cancelled = true
      window.clearTimeout(timer)
    }
  }, [search, effectiveExcludeSearch, removedMode, removedSearchSongs])

  const removedSuggestion = useMemo(() => {
    if (isXyxMode() || effectiveExcludeSearch || removedMode !== 'exclude' || !search.trim() || !removedSearchSongs?.length) return null
    const result = filterSongs(removedSearchSongs, {
      search,
      searchMode,
      excludeSearch: false,
      levelMin: null,
      levelMax: null,
      bpmMin: null,
      bpmMax: null,
      category: null,
      quick: 'all',
      artists: new Set(),
      favorites,
      played,
      aiMode: 'show',
      listenOnly: false,
      removedMode: 'only',
      personalCategoryId: null,
      personalCategorySongIds: null,
    })
    if (result.exact.length + result.fuzzy.length === 0) return null
    return {
      message: '삭제된 곡입니다. 상세필터에서 삭제된 곡 보기 옵션을 켜보세요.',
      actionLabel: '상세필터 열기',
      onApply: () => openMobileSheet('removed'),
    }
  }, [search, searchMode, effectiveExcludeSearch, removedMode, removedSearchSongs, favorites, played, openMobileSheet])

  const categorySuggestion = useMemo(() => {
    if (effectiveExcludeSearch || !search.trim() || !category) return null
    const levelBounds = {
      levelMin: meta?.level_min ?? levelMin,
      levelMax: meta?.level_max ?? levelMax,
    }
    const result = filterSongs(songs, {
      search,
      searchMode,
      ...levelBounds,
      bpmMin,
      bpmMax,
      category: null,
      quick,
      flagNew,
      flagVariants,
      flagFavorite,
      flagMyPlayed,
      artists,
      favorites,
      played,
      aiMode, listenOnly, removedMode,
      personalCategoryId, personalCategorySongIds,
    })
    const currentDistinct = distinctSongCount([...filtered.exact, ...filtered.fuzzy])
    const expandedDistinct = distinctSongCount([...result.exact, ...result.fuzzy])
    if (expandedDistinct <= currentDistinct) return null
    return {
      onApply: () => setCategoryDirect(null),
      message: '다른 난이도에도 일치하는 곡이 있어요.',
      actionLabel: '전체 난이도로 검색',
    }
  }, [search, effectiveExcludeSearch, category, meta, levelMin, levelMax, bpmMin, bpmMax, songs, searchMode, quick, flagNew, flagVariants, flagFavorite, flagMyPlayed, artists, favorites, played, filtered.exact, filtered.fuzzy, setCategoryDirect, aiMode, listenOnly, removedMode, personalCategoryId, personalCategorySongIds])

  if (isMobile) {
    return (
      <div className="app-mobile" data-cat={category || undefined}>
        <MobileHeader searchScope={searchScope} />
        {loading
          ? <CatalogLoadingState isMobile />
          : error
            ? <CatalogErrorState message={error} onRetry={loadCatalog} isMobile />
            : <SongsTable exact={filtered.exact} fuzzy={filtered.fuzzy} isMobile categorySuggestion={categorySuggestion} removedSuggestion={removedSuggestion} onClearDifficulty={clearDifficulty} showSearchActions />
        }
        <DetailedFilters songs={songs} isMobile showRemovedFilter={!isXyxMode()} />
      </div>
    )
  }

  const catalogPanelOpen = modalOpen && !isMobile

  return (
    <div className={`app song-list-layout${catalogPanelOpen ? ' catalog-panel-open' : ''}`} data-cat={category || undefined}>
      <Sidebar songs={songs} filtered={filtered.exact} loading={loading} error={error} />
      <main className="main">
        <TopBar
          filteredCount={totalFiltered}
          totalCount={songs.length}
          loading={loading}
          error={error}
          searchScope={searchScope}
          showOriginalBpmToggle
          originalBpmAvailable={isXyxMode() || originalBpmAvailable}
          showMyPerceivedToggle={!isXyxMode()}
          showCategoryListToggle
          myPerceivedStatus={myPerceived.status}
          onRetryMyPerceived={myPerceived.retry}
        />
        {!loading && !error && <FilterBar />}
        {loading
          ? <CatalogLoadingState />
          : error
            ? <CatalogErrorState message={error} onRetry={loadCatalog} />
            : <SongsTable
                exact={filtered.exact}
                fuzzy={filtered.fuzzy}
                categorySuggestion={categorySuggestion}
                removedSuggestion={removedSuggestion}
                onClearDifficulty={clearDifficulty}
                showSearchActions
                catalogOpen={catalogPanelOpen}
                myPerceivedLevels={myPerceived.levels}
                showCategoryLabels
                onOriginalBpmAvailabilityChange={!isXyxMode() ? setOriginalBpmAvailable : undefined}
              />
        }
      </main>
      <DetailedFilters songs={songs} showRemovedFilter={!isXyxMode()} />
    </div>
  )
}
