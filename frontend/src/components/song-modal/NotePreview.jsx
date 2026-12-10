import { useEffect, useRef, useState } from 'react'
import './note-preview.css'

const ENDPOINT = '/api/admin/note-previews/8072'
const COLORS = ['#62d9df', '#ffb76f', '#acafff', '#ee9ee3']
const ROTATIONS = [-Math.PI / 2, Math.PI, 0, Math.PI / 2]

function paintArrow(ctx, x, y, lane, size, target = false) {
  ctx.save()
  ctx.translate(x, y)
  ctx.rotate(ROTATIONS[lane])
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
  ctx.fillStyle = target ? '#1a2336' : COLORS[lane]
  ctx.fill()
  ctx.strokeStyle = target ? '#9aa9c3' : '#101724'
  ctx.lineWidth = 1.5 / size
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

function NoteLanes({ audio, notes }) {
  const canvas = useRef(null)
  useEffect(() => {
    const node = canvas.current
    const player = audio.current
    const ctx = node.getContext('2d')
    if (!ctx || !player) return
    let frame = 0
    let width = 0
    let height = 0
    function paint() {
      cancelAnimationFrame(frame)
      const now = player.currentTime * 1000
      const hit = height - 28
      const horizon = 900
      const laneWidth = Math.min(width / 4, 100)
      const left = (width - laneWidth * 4) / 2
      const size = Math.min(15, laneWidth * .25, hit * .046)
      if (size <= 0) return
      ctx.fillStyle = '#151c2b'
      ctx.fillRect(0, 0, width, height)
      for (let lane = 0; lane < 4; lane++) {
        ctx.fillStyle = lane % 2 ? '#1d283c' : '#192336'
        ctx.fillRect(left + lane * laneWidth, 0, laneWidth - 1, height)
      }
      ctx.fillStyle = '#a2afc6'
      ctx.fillRect(left, hit - 1, laneWidth * 4, 2)
      for (let lane = 0; lane < 4; lane++) {
        paintArrow(ctx, left + (lane + .5) * laneWidth, hit, lane, size, true)
      }
      for (let i = firstAt(notes, now - 75); i < notes.length; i++) {
        const [at, lane] = notes[i]
        const delta = at - now
        if (delta > horizon) break
        const x = left + (lane + .5) * laneWidth
        const y = hit - Math.max(0, delta) / horizon * (hit + size)
        ctx.globalAlpha = delta < 0 ? 1 + delta / 75 : 1
        paintArrow(ctx, x, y, lane, size)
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
  return <canvas ref={canvas} className="note-preview-lanes" role="img" aria-label="왼쪽, 아래, 위, 오른쪽 화살표가 위에서 하단 판정선으로 내려오는 노트 미리보기" />
}

const clock = value => `${Math.floor(value / 60)}:${String(Math.floor(value % 60)).padStart(2, '0')}`

export default function NotePreview() {
  const audio = useRef(null)
  const [notes, setNotes] = useState([])
  const [error, setError] = useState('')
  const [attempt, setAttempt] = useState(0)
  const [tenths, setTenths] = useState(10)
  const [playing, setPlaying] = useState(false)
  const [time, setTime] = useState(0)
  const [duration, setDuration] = useState(0)

  useEffect(() => {
    const controller = new AbortController()
    fetch(`${ENDPOINT}/timeline`, { signal: controller.signal, cache: 'no-store' })
      .then(async response => {
        if (!response.ok) throw new Error()
        const data = await response.json()
        if (!Array.isArray(data.notes) || !data.notes.length) throw new Error()
        if (!controller.signal.aborted) setNotes(data.notes)
      })
      .catch(() => { if (!controller.signal.aborted) setError('노트 기록을 불러오지 못했습니다.') })
    return () => controller.abort()
  }, [attempt])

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
    <section className="note-preview" aria-label="Chasing 8.5 노트 미리보기">
      <audio ref={audio} preload="metadata" src={notes.length ? `${ENDPOINT}/audio` : undefined}
        onLoadedMetadata={e => {
          const player = e.currentTarget
          if (Number.isFinite(player.duration)) setDuration(player.duration)
          player.playbackRate = tenths / 10
        }}
        onTimeUpdate={e => setTime(e.currentTarget.currentTime)}
        onPlay={() => setPlaying(true)} onPause={() => setPlaying(false)} onEnded={() => setPlaying(false)}
        onError={() => { if (audio.current?.getAttribute('src')) setError('음원을 불러오지 못했습니다.') }} />
      <NoteLanes audio={audio} notes={notes} />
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
          : notes.length ? `올콤보 기록 · ${notes.length.toLocaleString('ko-KR')}개 노트` : '노트 기록을 불러오는 중…'}
      </div>
    </section>
  )
}
