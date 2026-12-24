import axios from 'axios'
import { catalogAccept, decodeCatalog } from './catalog'
import { apiPath, isXyxMode } from '../utils/serverMode'

export const api = axios.create({ baseURL: '/api', withCredentials: true })

let _rateLimitAlertCooldown = 0
api.interceptors.response.use(
  r => r,
  err => {
    if (err.response?.status === 429 && !err.config?.skipRateLimitAlert) {
      const now = Date.now()
      if (now - _rateLimitAlertCooldown > 3000) {
        _rateLimitAlertCooldown = now
        alert('요청이 너무 잦아요. 잠시 후 다시 시도해주세요.')
      }
    }
    return Promise.reject(err)
  }
)

function onFirstVisit(load) {
  let pending
  if (/^\/(music|xyx)\/?$/.test(globalThis.location?.pathname)) {
    pending = load()
    pending.catch(() => {})
  }
  return () => {
    const initial = pending
    pending = null
    return initial ?? load()
  }
}

function requestSongs(includeRemoved = false) {
  return api.get(apiPath('/songs', '/xyx/songs'), {
    headers: { Accept: catalogAccept },
    params: includeRemoved && !isXyxMode() ? { include_removed: true } : {},
  }).then(r => decodeCatalog(r.data))
}

const activeSongs = onFirstVisit(requestSongs)
export const getSongs = (includeRemoved = false) => includeRemoved && !isXyxMode() ? requestSongs(true) : activeSongs()
export const getMeta = onFirstVisit(() => api.get(apiPath('/meta', '/xyx/meta')).then(r => r.data))
export const getPersonalCategoryFilters = onFirstVisit(() =>
  api.get(apiPath('/personal-categories/filters', '/xyx-categories/filters')).then(r => r.data)
)
