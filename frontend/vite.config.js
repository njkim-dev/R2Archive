import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

export default defineConfig({
  build: {
    rolldownOptions: {
      input: { index: 'index.html', catalog: 'src/api/catalogEntry.js' },
    },
  },
  plugins: [react(), {
    name: 'start-catalog',
    apply: 'build',
    transformIndexHtml(html, { bundle }) {
      const entry = Object.values(bundle).find(file =>
        file.type === 'chunk' && file.isEntry && file.facadeModuleId?.endsWith('/api/catalogEntry.js')
      )
      if (!entry) throw new Error('Missing catalog entry')
      return [{
        tag: 'script',
        attrs: { type: 'module', async: true, crossorigin: true, src: '/' + entry.fileName },
        injectTo: 'head-prepend',
      }]
    },
  }],
  server: {
    watch: {
      ignored: [/(?:^|[\\/])(?:test-results[^\\/]*|playwright-report)(?:[\\/]|$)/],
    },
    proxy: {
      '/api': 'http://localhost:8000',
    },
  },
})
