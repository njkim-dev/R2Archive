import { chromium } from '@playwright/test'
import { preview } from 'vite'
import { resolve } from 'node:path'

const songs = Array.from({ length: 2400 }, (_, index) => ({
  id: index + 1, name: 'Song ' + index, artist: 'Artist ' + index % 101, level: 8, bpm: 160,
  aliases: ['Alias ' + index], artist_aliases: [], play_count: 12, favorite_count: 3, combo: 600,
  time: '2:00', is_new: false, file_order: index, youtube_url: '',
}))
const meta = { total_count: songs.length, level_min: 1, level_max: 12, bpm_min: 90, bpm_max: 200, top_artists: [] }
const median = values => [...values].sort((a,b) => a - b)[Math.floor(values.length / 2)]
const browser = await chromium.launch()
try {
  for (const dir of process.argv.slice(2)) {
    const server = await preview({
      configFile: false, root: process.cwd(), build: { outDir: resolve(dir) },
      preview: { host: '127.0.0.1', port: 4181, strictPort: true },
    })
    try {
      for (const width of [1440, 390]) {
        const startup = []
        const search = []
        for (let i = 0; i < 5; i++) {
          const page = await browser.newPage({ viewport: { width, height: 900 } })
          await page.route('**/*', route => {
            const url = new URL(route.request().url())
            if (url.hostname !== '127.0.0.1') return route.abort()
            if (!url.pathname.startsWith('/api/')) return route.continue()
            const json = url.pathname === '/api/songs' ? songs : url.pathname === '/api/meta' ? meta :
              url.pathname === '/api/auth/me' ? { user: null } : []
            return route.fulfill({ json })
          })
          await page.goto('http://127.0.0.1:4181/', { waitUntil: 'domcontentloaded' })
          await page.waitForFunction(() => document.querySelector('[data-song-id]'))
          startup.push(await page.evaluate(() => performance.now()))
          search.push(await page.evaluate(async () => {
            const input = document.querySelector('#catalog-search-input')
            const start = performance.now()
            Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, 'Song 1843')
            input.dispatchEvent(new Event('input', { bubbles: true }))
            await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))
            if (document.querySelector('[data-song-id]')?.dataset.songId !== '1844') throw Error('Search result mismatch')
            return performance.now() - start
          }))
          await page.close()
        }
        console.log('Browser median', dir, width, 'first row ms', median(startup), 'search through next frame ms', median(search))
      }
    } finally {
      await new Promise(resolve => server.httpServer.close(resolve))
    }
  }
} finally {
  await browser.close()
}
