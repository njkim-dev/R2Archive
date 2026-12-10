import { useEffect, useRef, useState } from 'react'
import './note-preview.css'

const COLORS = ['#62d9df', '#ffb76f', '#acafff', '#ee9ee3']
const ROTATIONS = [-Math.PI / 2, Math.PI, 0, Math.PI / 2]

function paintArrow(ctx, x, y, direction, size) {
  ctx.save()
  ctx.translate(x, y)
  ctx.rotate(ROTATIONS[direction])
  ctx.scale(size, size)
  ctx.beginPath()
  ctx.moveTo(0, -1)
  ctx.lineTo(.96, -.05)
  ctx.lineTo(.38, -.05)
  ctx.lineTo(.38, .9)
  ctx.lineTo(-.38, .9)
  ctx.lineTo(-.38, -.05)
  ctx.lineTo(-.96, -.05)
  ctx.closePath()
  ctx.lineJoin = 'round'
  ctx.fillStyle = COLORS[direction]
  ctx.fill()
  ctx.strokeStyle = '#101724'
  ctx.lineWidth = 2 / size
  ctx.stroke()
  ctx.restore()
}

function firstAt(notes, ms) {
  let left = 0
  let right = notes.length
  while (left < right) {
    const mid = (left + right) >>> 1
    if (notes[mid][0] < ms) left = mid + 1
    else right = mid
  }
  return left
}

function NoteColumn({ audio, notes }) {
  const canvas = useRef(null)
  useEffect(() => {
    const node = canvas.current
    const player = audio.current
    const ctx = node.getContext('2d')
    if (!ctx || !player) return
    let frame = 0
    let width = 0
    let height = 0
    const longestHold = notes.reduce((longest, [head, , end = head]) => Math.max(longest, end - head), 0)
    function paint() {
      cancelAnimationFrame(frame)
      const now = player.currentTime * 1000
      const hit = height - 30
      const horizon = 780
      const size = Math.min(26, width * .2, hit * .044)
      if (size <= 0) return
      ctx.fillStyle = '#1d283c'
      ctx.fillRect(0, 0, width, height)
      ctx.fillStyle = '#a2afc6'
      ctx.fillRect(0, hit - 1, width, 2)
      for (let i = firstAt(notes, now - longestHold - 75); i < notes.length; i++) {
        const [at, direction, end = at] = notes[i]
        const delta = at - now
        if (delta > horizon) break
        if (end < now - 75) continue
        const pixelsPerMs = (hit + size) / horizon
        let y = hit - delta * pixelsPerMs
        ctx.globalAlpha = end < now ? 1 - (now - end) / 75 : 1
        if (end > at) {
          y = Math.min(hit, y)
          const tailY = Math.max(0, hit - (end - now) * pixelsPerMs)
          ctx.fillStyle = COLORS[direction]
          ctx.fillRect((width - size) / 2, tailY, size, Math.max(0, y - tailY))
        }
        paintArrow(ctx, width / 2, y, direction, size)
      }
      ctx.globalAlpha = 1
      if (!player.paused && !player.ended) frame = requestAnimationFrame(paint)
    }
    function resize() {
      width = node.clientWidth
      height = node.clientHeight
      const scale = Math.min(window.devicePixelRatio || 1, 3)
      node.width = Math.round(width * scale)
      node.height = Math.round(height * scale)
      ctx.setTransform(scale, 0, 0, scale, 0, 0)
      paint()
    }
    const observer = new ResizeObserver(resize)
    observer.observe(node)
    const events = ['play', 'playing', 'pause', 'seeking', 'seeked', 'ended', 'loadedmetadata', 'ratechange']
    for (const name of events) player.addEventListener(name, paint)
    resize()
    return () => {
      observer.disconnect()
      for (const name of events) player.removeEventListener(name, paint)
      cancelAnimationFrame(frame)
    }
  }, [audio, notes])
  return <canvas ref={canvas} className="note-preview-column" role="img" aria-label="네 방향 화살표가 가운데 한 줄로 위에서 하단 판정선까지 내려오는 노트 미리보기" />
}

const clock = value => `${Math.floor(value / 60)}:${String(Math.floor(value % 60)).padStart(2, '0')}`

export default function NotePreview({ song }) {
  const endpoint = `/api/admin/note-previews/${song.id}`
  const audio = useRef(null)
  const [notes, setNotes] = useState([])
  const [recordLabel, setRecordLabel] = useState('')
  const [error, setError] = useState('')
  const [attempt, setAttempt] = useState(0)
  const [tenths, setTenths] = useState(10)
  const [playing, setPlaying] = useState(false)
  const [time, setTime] = useState(0)
  const [duration, setDuration] = useState(0)

  useEffect(() => {
    const controller = new AbortController()
    fetch(`${endpoint}/timeline`, { signal: controller.signal, cache: 'no-store' })
      .then(async response => {
        if (!response.ok) throw new Error()
        const data = await response.json()
        if (!Array.isArray(data.notes) || !data.notes.length) throw new Error()
        if (!controller.signal.aborted) {
          setRecordLabel(data.recordLabel || '올콤보 기록')
          setNotes(data.notes)
        }
      })
      .catch(() => { if (!controller.signal.aborted) setError('노트 기록을 불러오지 못했습니다.') })
    return () => controller.abort()
  }, [attempt, endpoint])

  useEffect(() => {
    const player = audio.current
    return () => { player.pause() }
  }, [])

  function changeRate(step) {
    const next = Math.min(20, Math.max(5, tenths + step))
    audio.current.playbackRate = next / 10
    setTenths(next)
  }
  async function toggle() {
    const player = audio.current
    if (!player.paused) { player.pause(); return }
    if (player.ended) player.currentTime = 0
    try { await player.play() }
    catch (e) { if (e.name !== 'AbortError') setError('음악을 재생하지 못했습니다.') }
  }
  function retry() {
    setError('')
    setNotes([])
    setTime(0)
    setDuration(0)
    audio.current.load()
    setAttempt(n => n + 1)
  }
  return (
    <section className="note-preview" aria-label={`${song.name} ${song.level.toFixed(1)} 노트 미리보기`}>
      <audio ref={audio} preload="metadata" src={notes.length ? `${endpoint}/audio` : undefined}
        onLoadedMetadata={e => {
          const player = e.currentTarget
          if (Number.isFinite(player.duration)) setDuration(player.duration)
          player.playbackRate = tenths / 10
        }}
        onTimeUpdate={e => setTime(e.currentTarget.currentTime)}
        onPlay={() => setPlaying(true)} onPause={() => setPlaying(false)} onEnded={() => setPlaying(false)}
        onError={() => { if (audio.current?.getAttribute('src')) setError('음원을 불러오지 못했습니다.') }} />
      <NoteColumn audio={audio} notes={notes} />
      <div className="note-preview-controls">
        <button type="button" disabled={!notes.length || !!error} onClick={toggle}>{playing ? '일시정지' : '재생'}</button>
        <span className="note-preview-time">{clock(time)} / {clock(duration)}</span>
        <div className="note-preview-rate">
          <button type="button" aria-label="0.1배 느리게" disabled={tenths === 5} onClick={() => changeRate(-1)}>−</button>
          <output aria-label="재생 속도">{(tenths / 10).toFixed(1)}배</output>
          <button type="button" aria-label="0.1배 빠르게" disabled={tenths === 20} onClick={() => changeRate(1)}>+</button>
        </div>
      </div>
      <input aria-label="재생 위치" type="range" min="0" max={duration || 0} step=".01"
        disabled={!duration || !!error} value={Math.min(time, duration)}
        onChange={e => {
          const position = Number(e.target.value)
          setTime(position)
          audio.current.currentTime = position
        }} />
      <div className="note-preview-status" role="status">
        {error ? <>{error} <button type="button" onClick={retry}>다시 시도</button></>
          : notes.length ? `${recordLabel} · ${notes.length.toLocaleString('ko-KR')}개 노트` : '노트 기록을 불러오는 중…'}
      </div>
    </section>
  )
}
