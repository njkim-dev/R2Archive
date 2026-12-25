import { useLayoutEffect, useRef } from 'react'

const MAX_COVERS = 192
const MAX_PIXELS = 4 * 1024 * 1024
const idle = new Map()
let pixels = 0

function take(image) {
  pixels -= idle.get(image).size
  idle.delete(image)
  return image
}

function acquire(src) {
  for (const [image, entry] of idle) {
    if (entry.src === src) return take(image)
  }
  return null
}

function release(image, src) {
  const size = image.naturalWidth * image.naturalHeight
  if (!image.complete || !size || size > MAX_PIXELS || image.getAttribute('src') !== src) return
  while (idle.size >= MAX_COVERS || pixels + size > MAX_PIXELS) {
    take(idle.keys().next().value)
  }
  idle.set(image, { src, size })
  pixels += size
}

function loadWhenVisible(image, src) {
  if (typeof IntersectionObserver === 'undefined') {
    image.src = src
    return
  }
  let timer
  let visible = false
  let stopped = false
  function stop() {
    stopped = true
    clearTimeout(timer)
    observer.disconnect()
    document.removeEventListener('scroll', schedule, true)
  }
  function schedule() {
    clearTimeout(timer)
    if (visible && !stopped) timer = setTimeout(() => {
      stop()
      image.src = src
    }, 120)
  }
  const observer = new IntersectionObserver(entries => {
    visible = entries[entries.length - 1].isIntersecting
    schedule()
  })
  document.addEventListener('scroll', schedule, { capture: true, passive: true })
  observer.observe(image)
  return stop
}

export default function CatalogCover({ src, fallbackSrc }) {
  const host = useRef(null)
  useLayoutEffect(() => {
    const cached = acquire(src)
    const image = cached || new Image()
    if (!cached) {
      image.alt = ''
      image.draggable = !!fallbackSrc
      Object.assign(image.style, { width: '100%', height: '100%', objectFit: 'cover', borderRadius: 'inherit' })
    }
    image.onerror = () => {
      if (fallbackSrc && image.getAttribute('src') === src && fallbackSrc !== src) {
        image.src = fallbackSrc
      } else {
        image.style.display = 'none'
      }
    }
    host.current.appendChild(image)
    const stop = cached ? null : loadWhenVisible(image, src)
    return () => {
      stop?.()
      image.onerror = null
      image.remove()
      release(image, src)
    }
  }, [src, fallbackSrc])
  return <span ref={host} style={{ display: 'contents', borderRadius: 'inherit' }} />
}
