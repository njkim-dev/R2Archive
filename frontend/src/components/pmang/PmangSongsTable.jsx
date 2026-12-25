import { useCallback, useMemo, useRef, useEffect } from 'react'
import { FixedSizeList } from 'react-window'
import AutoSizer from 'react-virtualized-auto-sizer'
import useStore from '../../store/useStore'
import { CatalogCover, VirtualSongRow, songRowKey, useElementWidth } from '../songs-table/SongRows'
import { CATALOG_FULL_TABLE_MIN_WIDTH, columnKey, hideColumnsForWidth, templateFromHeaders } from '../songs-table/TableLayout'
import { levelBarColor, artworkBg, bpmWaveBars, fmt, fmtBpm, staticUrl } from '../../utils/helpers'

const COL_TEMPLATE = '56px 72px 2fr 1fr 96px 100px 110px 90px'

const HEADERS = [
  { label: '',         key: null,         cls: '' },
  { label: '#',        key: 'game_index', cls: 'num' },
  { label: '곡명',     key: 'name',       cls: '' },
  { label: '아티스트', key: 'artist',     cls: '' },
  { label: '난이도',   key: 'level',      cls: 'num' },
  { label: 'BPM',      key: 'bpm',        cls: 'num' },
  { label: '콤보',     key: 'combo',      cls: 'num' },
  { label: '즐겨찾기', key: 'favorite_count', cls: 'num' },
]
const COMPACT_HEADERS = [
  { label: '곡명', key: 'name', cls: '' },
  { label: '아티스트', key: 'artist', cls: '' },
  { label: '난이도', key: 'level', cls: 'num' },
]

function openRowFromKeyboard(e, song, onClick) {
  if (e.target !== e.currentTarget) return
  if (e.key !== 'Enter' && e.key !== ' ') return
  e.preventDefault()
  onClick?.(song)
}

function rowAriaLabel(song) {
  return `${song.name}, ${song.artist}, 난이도 ${(song.level / 2).toFixed(1)}. Enter 또는 Space로 상세 열기`
}

function YoutubeLinkIcon({ song }) {
  if (!song.youtube_url) return null
  return (
    <button
      type="button"
      className="song-youtube-icon"
      data-tooltip="YouTube에서 듣기"
      aria-label="YouTube에서 듣기"
      onClick={e => {
        e.stopPropagation()
        window.open(song.youtube_url, '_blank', 'noopener,noreferrer')
      }}
    >
      ♪
    </button>
  )
}

function TableHeader({ sort, onSort, headers = HEADERS, colTemplate = COL_TEMPLATE }) {
  return (
    <div className="tbl-header" style={{ gridTemplateColumns: colTemplate }} role="row">
      {headers.map(({ label, key, cls }, i) => {
        const content = (
          <>
            {label}
            {key && sort.key === key && <span className="arrow" aria-hidden="true">{sort.dir === 'asc' ? '▲' : '▼'}</span>}
            {key && sort.key !== key && <span style={{ color: 'var(--fg-4)', fontSize: 9, opacity: 0.5 }} aria-hidden="true">⇅</span>}
          </>
        )
        if (!key) return <div key={i} className={`th ${cls}`} role="columnheader" aria-label={label || '즐겨찾기'}>{content}</div>
        const direction = sort.key === key ? (sort.dir === 'asc' ? '오름차순' : '내림차순') : '정렬되지 않음'
        return (
          <button
            type="button"
            key={i}
            className={`th ${cls}${sort.key === key ? ' sorted' : ''}`}
            role="columnheader"
            aria-sort={sort.key === key ? (sort.dir === 'asc' ? 'ascending' : 'descending') : 'none'}
            aria-label={`${label} 기준 정렬, 현재 ${direction}`}
            onClick={() => onSort(key)}
          >
            {content}
          </button>
        )
      })}
    </div>
  )
}

function SongRow({ song, style, onClick, isFav, canFav, onToggleFav, compact = false, colTemplate = COL_TEMPLATE, hiddenColumns, active = false }) {
  const showColumn = (key) => !hiddenColumns?.has(key)
  const displayLv = song.level / 2
  const lvInt = Math.floor(displayLv)
  const lvDec = displayLv % 1 === 0 ? '.0' : '.5'
  const comboPct = Math.min(100, ((song.combo || 0) / 2000) * 100)
  const bpmTier =
    song.bpm >= 220 ? 'hot'
      : song.bpm >= 200 ? 'warm'
      : song.bpm < 120 ? 'cool'
      : undefined

  if (compact) {
    return (
      <div
        className={`tbl-row tbl-row-compact${active ? ' is-catalog-active' : ''}`}
        data-song-id={song.id}
        data-bpm-tier={bpmTier}
        style={{ ...style, gridTemplateColumns: colTemplate }}
        role="row"
        tabIndex={0}
        aria-label={rowAriaLabel(song)}
        onClick={() => onClick?.(song)}
        onKeyDown={e => openRowFromKeyboard(e, song, onClick)}
      >
        <div key="title" className="td" role="cell">
          <div className="title-cell">
            <div className="title-thumb" style={{ background: artworkBg(song.id) }}>
              {song.image && (
                <CatalogCover
                  src={staticUrl(song.image)}
                  alt=""
                  style={{ width: '100%', height: '100%', objectFit: 'cover', borderRadius: 'inherit' }}
                  onError={e => {
                    const el = e.currentTarget
                    if (!el.dataset.fallback) {
                      el.dataset.fallback = '1'
                      const basename = song.image.split('/').pop()
                      el.src = staticUrl(`rnr_image/img_music/${basename}`)
                    } else {
                      el.style.display = 'none'
                    }
                  }}
                />
              )}
            </div>
            <span className="title-main">{song.name}</span>
            <YoutubeLinkIcon song={song} />
          </div>
        </div>

        {showColumn('artist') && <div className="td artist-cell" style={{ overflow: 'hidden', textOverflow: 'ellipsis' }} role="cell">
          {song.artist}
        </div>}

        {showColumn('level') && <div className="td num level-cell" style={{ '--lv-bar': levelBarColor(displayLv) }} role="cell">
          <span className="level-val">
            <span className="int">{lvInt}</span>
            <span className="dec">{lvDec}</span>
          </span>
        </div>}
      </div>
    )
  }

  return (
    <div
      className={`tbl-row${active ? ' is-catalog-active' : ''}`}
      data-song-id={song.id}
      data-bpm-tier={bpmTier}
      style={{ ...style, gridTemplateColumns: colTemplate }}
      role="row"
      tabIndex={0}
      aria-label={rowAriaLabel(song)}
      onClick={() => onClick?.(song)}
      onKeyDown={e => openRowFromKeyboard(e, song, onClick)}
    >
      <div className="td" role="cell">
        <div className="idx-cell">
          <button
            className={`fav-btn${isFav ? ' on' : ''}`}
            data-tooltip={canFav ? (isFav ? '즐겨찾기 해제' : '즐겨찾기 추가') : '로그인 후 이용 가능'}
            aria-label={canFav ? (isFav ? '즐겨찾기 해제' : '즐겨찾기 추가') : '로그인 후 즐겨찾기 이용 가능'}
            onClick={e => { e.stopPropagation(); if (canFav) onToggleFav(song.id) }}
            disabled={!canFav}
          >{isFav ? '★' : '☆'}</button>
        </div>
      </div>

      {showColumn('game_index') && <div className="td num" style={{ color: 'var(--fg-3)' }} role="cell">{song.game_index}</div>}

      <div key="title" className="td" role="cell">
        <div className="title-cell">
          <div className="title-thumb" style={{ background: artworkBg(song.id) }}>
            {song.image && (
              <CatalogCover
                src={staticUrl(song.image)}
                alt=""
                style={{ width: '100%', height: '100%', objectFit: 'cover', borderRadius: 'inherit' }}
                onError={e => {
                  const el = e.currentTarget
                  if (!el.dataset.fallback) {
                    el.dataset.fallback = '1'
                    const basename = song.image.split('/').pop()
                    el.src = staticUrl(`rnr_image/img_music/${basename}`)
                  } else {
                    el.style.display = 'none'
                  }
                }}
              />
            )}
          </div>
          <span className="title-main">{song.name}</span>
          {song.youtube_candidate && (
            <span
              className="candidate-pill"
              data-tooltip={song.candidate_video_title || 'YouTube 후보'}
            >
              후보 {song.candidate_rank}
              {song.candidate_score != null && ` · ${Number(song.candidate_score).toFixed(2)}`}
            </span>
          )}
          <YoutubeLinkIcon song={song} />
        </div>
      </div>

      {showColumn('artist') && <div className="td artist-cell" style={{ overflow: 'hidden', textOverflow: 'ellipsis' }} role="cell">
        {song.artist}
      </div>}

      <div className="td num level-cell" style={{ '--lv-bar': levelBarColor(displayLv) }} role="cell">
        <span className="level-val">
          <span className="int">{lvInt}</span>
          <span className="dec">{lvDec}</span>
        </span>
      </div>

      <div className="td num bpm-cell" role="cell">
        <span className="bpm-num">{song.bpm_display || fmtBpm(song.bpm || 0)}</span>
        <div className="bpm-wave">
          {bpmWaveBars(song.bpm || 1).map((style, i) => <div key={i} className="bar" style={style} />)}
        </div>
      </div>

      {showColumn('combo') && <div className="td num" role="cell">
        <span className="combo-num">{song.combo ? fmt(song.combo) : '—'}</span>
        <div className="combo-bar">
          <div style={{ width: `${comboPct}%` }} />
        </div>
      </div>}

      {showColumn('favorite_count') && <div className="td num" style={{ color: song.favorite_count ? 'var(--fg-2)' : 'var(--fg-4)' }} role="cell">
        {song.favorite_count ? fmt(song.favorite_count) : '—'}
      </div>}
    </div>
  )
}

function MobileCard({ song, style, onClick, isFav, canFav, onToggleFav, active = false }) {
  const displayLv = song.level / 2
  const cat = displayLv >= 7 ? 'sun' : displayLv >= 4 ? 'moon' : 'star'
  const initials = (song.artist || '').split(/[\s_]+/).map(w => w[0]).join('').slice(0, 2).toUpperCase() || '?'
  const hasMusic = !!song.youtube_url
  const bpmText = song.bpm_display ? `${song.bpm_display} BPM` : `${fmtBpm(song.bpm || 0)} BPM`

  const openMusic = (e) => {
    e.stopPropagation()
    window.open(song.youtube_url, '_blank', 'noopener,noreferrer')
  }

  return (
    <div
      className={`mob-card${active ? ' is-catalog-active' : ''}`}
      data-song-id={song.id}
      style={style}
      role="group"
      tabIndex={0}
      aria-label={rowAriaLabel(song)}
      onClick={() => onClick?.(song)}
      onKeyDown={e => openRowFromKeyboard(e, song, onClick)}
    >
      {(hasMusic || canFav) && (
        <div className="mob-card-actions">
          {hasMusic && (
            <button
              type="button"
              className="mob-music-btn"
              onClick={openMusic}
              aria-label="YouTube에서 듣기"
              data-tooltip="YouTube에서 듣기"
            >
              ♪
            </button>
          )}
          {canFav && (
            <button
              className={`mob-fav-btn${isFav ? ' on' : ''}`}
              onClick={e => { e.stopPropagation(); onToggleFav(song.id) }}
              aria-label={isFav ? '즐겨찾기 해제' : '즐겨찾기 추가'}
            >{isFav ? '★' : '☆'}</button>
          )}
        </div>
      )}
      <div className="mob-art" style={{ background: artworkBg(song.id) }}>
        {song.image
          ? <CatalogCover
              src={staticUrl(song.image)}
              alt=""
              style={{ width: '100%', height: '100%', objectFit: 'cover', borderRadius: 'inherit' }}
              onError={e => {
                const el = e.currentTarget
                if (!el.dataset.fallback) {
                  el.dataset.fallback = '1'
                  const basename = song.image.split('/').pop()
                  el.src = staticUrl(`rnr_image/img_music/${basename}`)
                } else {
                  el.style.display = 'none'
                }
              }}
            />
          : <span style={{ fontFamily: '"JetBrains Mono",monospace', fontWeight: 700, fontSize: 13, color: 'oklch(0.98 0.01 270 / 0.9)' }}>
              {initials}
            </span>
        }
      </div>
      <div className="mob-card-main">
        <div className="mob-card-title">
          <span className="mob-card-name">{song.name}</span>
        </div>
        <div className="mob-card-artist">{song.artist}</div>
        <div className="mob-card-inline">
          <span className="mob-lv" data-cat={cat}>Lv {displayLv.toFixed(1)}</span>
          <span className="mob-sep">·</span>
          <span>{bpmText}</span>
          <span className="mob-sep">·</span>
          <span>{song.combo ? `${fmt(song.combo)}콤보` : '콤보 -'}</span>
          <span className="mob-sep">·</span>
          <span style={{ color: 'var(--fg-4)' }}>#{song.game_index}</span>
        </div>
      </div>
    </div>
  )
}

const SEPARATOR = { __type: 'separator' }

function SearchEmptyState({ search, isMobile }) {
  const hasSearch = !!search.trim()
  return (
    <div className={`search-empty${isMobile ? ' mobile' : ''}`}>
      <div className="search-empty-icon">♩</div>
      <div className="search-empty-title">{hasSearch ? '검색 결과가 없습니다.' : '조건에 맞는 곡이 없어요'}</div>
    </div>
  )
}

function SearchFilterHint({ suggestion, empty = false }) {
  if (!suggestion) return null
  return (
    <div className="search-filter-hint">
      <span>
        {empty
          ? '노래 난이도를 잘못 기억하신 것 같아요! 난이도 필터를 해제할까요?'
          : '혹시 원하는 결과가 나오지 않았다면 난이도 필터를 해제해보세요.'
        }
      </span>
      <button className="search-filter-hint-action" onClick={suggestion.onApply}>해제하기</button>
    </div>
  )
}

export default function PmangSongsTable({ exact, fuzzy, search, sort, onSort, onRowClick, isMobile = false, categorySuggestion = null, catalogOpen = false, activeSongId = null }) {
  const { user, pmangFavorites, togglePmangFavorite } = useStore()
  const [tableRef, tableWidth] = useElementWidth()
  const compact = catalogOpen && tableWidth < CATALOG_FULL_TABLE_MIN_WIDTH
  const columnWidth = Math.max(0, tableWidth - (compact ? 40 : 56) - 10)
  const baseHeaders = compact ? COMPACT_HEADERS : HEADERS
  const hiddenColumns = useMemo(() => hideColumnsForWidth(columnWidth, baseHeaders, compact), [columnWidth, baseHeaders, compact])
  const headers = baseHeaders.filter(header => !hiddenColumns.has(columnKey(header)))
  const colTemplate = templateFromHeaders(headers, columnWidth, compact)
  const canFav = !!user
  const listRef = useRef(null)

  const scrollOffsetRef = useRef(0)
  const savedOffsetRef = useRef(0)
  const prevSearchRef = useRef(search)
  const scrolledActiveRef = useRef(null)

  const items = useMemo(() => {
    if (!fuzzy.length) return exact
    return [...exact, SEPARATOR, ...fuzzy]
  }, [exact, fuzzy])

  useEffect(() => {
    const prev = prevSearchRef.current
    const curr = search
    const wasEmpty = !prev.trim()
    const isEmpty = !curr.trim()
    if (wasEmpty && !isEmpty) {
      savedOffsetRef.current = scrollOffsetRef.current
    } else if (!wasEmpty && isEmpty) {
      const offset = savedOffsetRef.current
      requestAnimationFrame(() => {
        listRef.current?.scrollTo(offset)
      })
    }
    prevSearchRef.current = curr
  }, [search])

  const handleScroll = useCallback(({ scrollOffset }) => {
    scrollOffsetRef.current = scrollOffset
  }, [])

  useEffect(() => {
    if (!activeSongId || items.length === 0) return
    const index = items.findIndex(item => item !== SEPARATOR && item.id === activeSongId)
    if (index < 0) return
    const key = `${activeSongId}:${index}:${isMobile ? 'm' : 'd'}`
    if (scrolledActiveRef.current === key) return
    const selectedRow = document.querySelector(`[data-song-id="${activeSongId}"].is-catalog-active`)
    if (selectedRow) {
      scrolledActiveRef.current = key
      return
    }
    scrolledActiveRef.current = key
    requestAnimationFrame(() => {
      if (typeof listRef.current?.scrollToItem === 'function') {
        listRef.current.scrollToItem(index, 'center')
      } else {
        listRef.current?.scrollTo(index * (isMobile ? 80 : 44))
      }
    })
  }, [activeSongId, items, isMobile])

  const renderRow = (item, style) => {
    if (item === SEPARATOR) {
      return (
        <div style={{ ...style, display: 'flex', alignItems: 'center', gap: 10, padding: '0 16px', color: 'var(--fg-4)', fontSize: 12 }}>
          <div style={{ width: 100, height: 1, background: 'var(--line-soft)', flexShrink: 0 }} />
          혹시 이런 곡을 찾으셨나요?
          <div style={{ flex: 1, height: 1, background: 'var(--line-soft)' }} />
        </div>
      )
    }
    const isFav = pmangFavorites?.has(item.id)
    const active = activeSongId === item.id
    if (isMobile) {
      return (
        <MobileCard
          song={item}
          style={style}
          onClick={onRowClick}
          isFav={isFav}
          canFav={canFav}
          onToggleFav={togglePmangFavorite}
          active={active}
        />
      )
    }
    return (
      <SongRow
        song={item}
        style={style}
        onClick={onRowClick}
        isFav={isFav}
        canFav={canFav}
        onToggleFav={togglePmangFavorite}
        compact={compact}
        colTemplate={colTemplate}
        hiddenColumns={hiddenColumns}
        active={active}
      />
    )
  }
  const rowData = { items, renderRow }

  if (isMobile) {
    const totalCount = exact.length + fuzzy.length
    return (
      <div className="mob-list-wrap">
        <div className="mob-meta">
          <span><b>{totalCount.toLocaleString()}</b> 곡</span>
        </div>
        <SearchFilterHint suggestion={categorySuggestion} empty={totalCount === 0} />
        {totalCount === 0
          ? (
            <SearchEmptyState search={search} isMobile />
          )
          : (
            <div style={{ flex: 1 }}>
              <AutoSizer>
                {({ height, width }) => (
                  <FixedSizeList
                    ref={listRef}
                    height={height}
                    width={width}
                    itemCount={items.length}
                    itemSize={80}
                    itemData={rowData}
                    itemKey={songRowKey}
                    onScroll={handleScroll}
                  >
                    {VirtualSongRow}
                  </FixedSizeList>
                )}
              </AutoSizer>
            </div>
          )
        }
      </div>
    )
  }

  return (
    <div ref={tableRef} className={`table-wrap${compact ? ' compact' : ''}`} role="table" aria-label="과거 피망곡 목록" aria-rowcount={items.length + 1}>
      <TableHeader
        sort={sort}
        onSort={onSort}
        headers={headers}
        colTemplate={colTemplate}
      />
      <SearchFilterHint suggestion={categorySuggestion} empty={items.length === 0} />
      <div className={`tbl-body${items.length === 0 ? ' tbl-body-empty' : ''}`} style={{ flex: 1, overflow: 'hidden' }} role="rowgroup">
        {items.length === 0 ? (
          <SearchEmptyState search={search} />
        ) : (
          <AutoSizer>
            {({ height, width }) => (
              <FixedSizeList
                ref={listRef}
                height={height}
                width={width}
                itemCount={items.length}
                itemSize={44}
                style={{ overflowX: 'hidden' }}
                itemData={rowData}
                itemKey={songRowKey}
                onScroll={handleScroll}
              >
                {VirtualSongRow}
              </FixedSizeList>
            )}
          </AutoSizer>
        )}
      </div>
    </div>
  )
}
