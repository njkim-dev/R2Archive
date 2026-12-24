import { useEffect, useRef, useState } from 'react'
import useStore from '../../store/useStore'
import { getPerceivedStats, submitPerceived, updatePerceived } from '../../api/client'
import { getAnonId } from '../../utils/helpers'

export default function PerceivedSection({ song, onStats }) {
  const [stats, setStats] = useState(null)
  const [selected, setSelected] = useState(null)
  const [opinion, setOpinion] = useState('')
  const [submitted, setSubmitted] = useState(false)
  const [busy, setBusy] = useState(false)
  const [failed, setFailed] = useState(false)
  const operation = useRef(0)
  const restored = useRef(null)
  const updateSongPerceived = useStore(s => s.updateSongPerceived)
  const user = useStore(s => s.user)
  const legacy = !user && !stats?.my_vote && localStorage.getItem('r2b_anon_id')

  useEffect(() => {
    const statsAnonId = user ? '' : getAnonId(song.id)
    let active = true
    operation.current++
    restored.current = null
    setFailed(false)
    setBusy(false)
    setSubmitted(false)
    setStats(null)
    setSelected(null)
    setOpinion('')
    Promise.resolve().then(() => active && getPerceivedStats(song.id, statsAnonId)).then(data => {
      if (!active) return
      setStats(data)
      onStats?.(data)
      setSelected(data.my_vote ? data.my_vote.level : null)
    }).catch(() => {
      if (active) onStats?.(null)
    })
    return () => { active = false; operation.current++ }
  }, [song.id, user?.id, onStats])

  const allSteps = []
  for (let v = 0.5; v <= 12.0 + 1e-9; v += 0.5) allSteps.push(+v.toFixed(1))

  const bins = stats?.bins ?? new Array(24).fill(0)
  const maxBin = Math.max(...bins, 1)
  const officialBin = Math.round((song.level - 0.5) * 2)

  const handleSubmit = async () => {
    if (selected == null || busy || !stats) return
    const request = ++operation.current
    setBusy(true)
    setFailed(false)
    try {
      let anonId = restored.current || getAnonId(song.id)
      let edit = Boolean(stats.my_vote) && Boolean(user || anonId)
      if (legacy && !edit && legacy !== anonId && /^[a-zA-Z0-9_-]{8,64}$/.test(legacy)) {
        const previous = await getPerceivedStats(song.id, legacy)
        if (operation.current !== request) return
        if (previous.my_vote) {
          restored.current = legacy
          anonId = legacy
          edit = true
        }
      }
      if (!user && !anonId) anonId = getAnonId(song.id, true)
      const payload = { anon_id: anonId, level: selected, opinion: opinion || null }
      await (edit ? updatePerceived : submitPerceived)(song.id, payload)
      const fresh = await getPerceivedStats(song.id, user ? null : anonId)
      if (operation.current !== request) return
      setStats(fresh)
      onStats?.(fresh)
      setSubmitted(true)
      updateSongPerceived(song.id, fresh.avg ?? null, fresh.total_votes ?? 0)
    } catch {
      if (operation.current === request) setFailed(true)
    } finally {
      if (operation.current === request) setBusy(false)
    }
  }

  const diff = selected != null ? selected - song.level : null

  return (
    <div className="perceived">
      <div className="perceived-head">
        <h5>유저 체감 레벨</h5>
        <span className="sub">
          표기: LV {song.level.toFixed(1)} · 투표{' '}
          <b style={{ color: 'var(--fg-3)' }}>{stats?.total_votes ?? 0}</b>명
        </span>
      </div>

      <div className="perceived-row">
        <div className="perceived-avg">
          <div className="big">{stats?.avg != null ? stats.avg.toFixed(1) : '—'}</div>
          <div className="lbl">체감 평균</div>
          {stats?.avg != null && (
            <div className="n">
              {(stats.avg - song.level) >= 0 ? '+' : ''}{(stats.avg - song.level).toFixed(2)} vs 표기
            </div>
          )}
        </div>
        <div style={{ flex: 1, minWidth: 0 }}>
          <div className="perceived-dist">
            {bins.map((v, i) => (
              <div
                key={i}
                className={`perceived-bar${i === officialBin ? ' highlight' : ''}`}
                style={{ height: `${maxBin ? (v / maxBin * 100) : 0}%` }}
                data-tooltip={`LV ${(0.5 + i * 0.5).toFixed(1)} — ${v}표`}
              />
            ))}
          </div>
          <div className="perceived-scale">
            <span>0.5</span><span>3.0</span><span>6.0</span><span>9.0</span><span>12.0</span>
          </div>
        </div>
      </div>

      <div className="perceived-notice">
        여러분의 데이터로 많은 사람들의 게임 환경을 개선합니다.<br/>
        부적절한 체감 난이도는 삭제됩니다.
      </div>

      <div className="perceived-form-block">
        <div style={{ fontSize: 11.5, color: 'var(--fg-3)', fontWeight: 500, marginBottom: 8 }}>
          내 체감 난이도를 선택해주세요
        </div>
        <div className="perceived-steps">
          {allSteps.map(v => (
            <button
              key={v}
              className={`perceived-step${v === song.level ? ' is-official' : ''}${selected === v ? ' on' : ''}`}
              disabled={busy}
              onClick={() => { setSelected(v); setSubmitted(false); setFailed(false) }}
              data-tooltip={v === song.level ? '표기 난이도' : ''}
            >
              {v.toFixed(1)}
            </button>
          ))}
        </div>

        {selected != null && (
          <div style={{ marginTop: 10, fontSize: 12, fontFamily: "'JetBrains Mono',monospace", color: diff > 0.3 ? 'oklch(0.75 0.18 25)' : diff < -0.3 ? 'var(--ok)' : 'var(--fg-4)' }}>
            공식 {song.level.toFixed(1)} → 내 체감 {selected.toFixed(1)} ({diff >= 0 ? '+' : ''}{diff?.toFixed(1)})
          </div>
        )}

        <div style={{ marginTop: 12 }}>
          <div style={{ fontSize: 11.5, color: 'var(--fg-3)', marginBottom: 6 }}>간단한 의견</div>
          <textarea
            value={opinion}
            disabled={busy}
            onChange={e => { setOpinion(e.target.value); setSubmitted(false); setFailed(false) }}
            placeholder="간단한 의견을 작성해주세요 (선택)"
            rows={2}
            style={{
              width: '100%', background: 'var(--surface-1)', border: '1px solid var(--line-soft)',
              borderRadius: 8, padding: '8px 10px', color: 'var(--fg)', fontSize: 12.5,
              fontFamily: 'inherit', resize: 'vertical', minHeight: 48, outline: 'none',
            }}
          />
        </div>
        <div style={{ display: 'flex', justifyContent: 'flex-end', marginTop: 12 }}>
          <button
            className="btn btn-primary"
            style={{ fontSize: 12, padding: '6px 14px' }}
            disabled={busy || submitted || !stats || selected == null}
            onClick={handleSubmit}
          >
            {busy ? '저장 중…' : submitted ? '등록됨 ✓' : failed ? '저장 실패 · 다시 시도' : legacy ? '기존 투표 확인 후 저장' : '등록'}
          </button>
        </div>
      </div>
    </div>
  )
}
