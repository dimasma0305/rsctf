import react from '@vitejs/plugin-react'
import { createHash } from 'node:crypto'
import path from 'node:path'
import process from 'node:process'
import { fileURLToPath } from 'node:url'
import { defineConfig, loadEnv } from 'vite'
import banner from 'vite-plugin-banner'
import { optimizeCssModules } from 'vite-plugin-optimize-css-modules'
import Pages from 'vite-plugin-pages'
import webfontDownload from 'vite-plugin-webfont-dl'
import { fetchContributors } from './plugins/vite-fetch-contributors.ts'
import { devHoneypots } from './plugins/vite-honeypots.mjs'
import { i18nVirtualManifest } from './plugins/vite-i18n-virtual-manifest.ts'
import { manifestName, privateUiTraces } from './plugins/vite-private-ui-traces.ts'

export default defineConfig(({ mode }) => {
  const env = loadEnv(mode, process.cwd())
  const __dirname = path.dirname(fileURLToPath(import.meta.url))

  const TARGET = env.VITE_BACKEND_URL ?? 'http://localhost:8080'
  const current = new Date()

  const BANNER =
    `/* RS::CTF Web @${env.VITE_APP_GIT_NAME ?? 'source'}\n * \n` +
    ` * Source    : https://github.com/dimasma0305/rsctf\n` +
    ` * Licensing : See /legal/LICENSING.md and /legal/third-party/CreepJS-LICENSE.txt\n` +
    ` * Commit    : ${env.VITE_APP_GIT_SHA ?? 'Source build'}\n` +
    (env.VITE_APP_BUILD_TIMESTAMP ? ` * Build     : ${env.VITE_APP_BUILD_TIMESTAMP}\n` : '') +
    ` * Copyright (C) ${current.getFullYear()} RSCTF contributors.\n */`

  // vite-plugin-banner writes after Rolldown hashes the output, including
  // workers and imported .mjs assets. Give distinct banners distinct URLs.
  const bannerHash = createHash('sha256').update(BANNER).digest('hex').slice(0, 16)
  const output = {
    hashCharacters: 'base36',
    chunkFileNames: `static/${bannerHash}.[hash].js`,
    assetFileNames: `static/${bannerHash}.[hash].[ext]`,
    entryFileNames: `static/[name].${bannerHash}.[hash].js`,
  } as const

  console.log(`Using backend URL: ${TARGET}`)

  return {
    resolve: {
      tsconfigPaths: true,
      alias: [
        { find: '@creepjs', replacement: path.resolve(__dirname, 'src/lib/creepjs/src') },
        // React-PDF's engine and worker must both include upstream browser polyfills.
        { find: /^pdfjs-dist$/, replacement: 'pdfjs-dist/legacy/build/pdf.mjs' },
      ],
    },
    server: {
      port: 63000,
      // Vite compiles this list before configResolved. Keep its built-in
      // denials when adding the private file next to the public build.
      fs: {
        deny: [
          '.env',
          '.env.*',
          '*.{crt,pem,key,p12,pfx,cer,der}',
          '.npmrc',
          '.yarnrc.yml',
          '**/.git/**',
          '**/' + manifestName,
        ],
      },
      // Allow tunneling via cloudflared/ngrok/etc for remote preview.
      allowedHosts: true,
      proxy: {
        '/healthz': TARGET,
        '/api': {
          target: TARGET,
          ws: true,
        },
        '/swagger': TARGET,
        '/assets': TARGET,
        '/hub': {
          target: TARGET,
          changeOrigin: false,
          ws: true,
        },
        '/install': TARGET,
        '/favicon.webp': TARGET,
      },
    },
    preview: { port: 64000 },
    worker: {
      format: 'es',
      rolldownOptions: { output },
    },
    build: {
      outDir: 'build',
      assetsDir: 'static',
      cssMinify: 'esbuild',
      cssCodeSplit: false,
      chunkSizeWarningLimit: 2400,
      reportCompressedSize: true,
      sourcemap: 'hidden',
      rolldownOptions: { output: { ...output, sourcemapExcludeSources: true } },
    },
    plugins: [
      devHoneypots(TARGET),
      react(),
      banner(BANNER),
      webfontDownload(
        [
          'https://fonts.googleapis.com/css2?family=JetBrains+Mono:ital,wght@0,100..800;1,100..800&family=Lexend:wght@100..900&display=swap',
        ],
        {
          injectAsStyleTag: false,
          async: false,
        }
      ),
      Pages({ dirs: [{ dir: './src/pages', baseRoute: '', filePattern: '**/*.tsx' }] }),
      i18nVirtualManifest(),
      fetchContributors(),
      optimizeCssModules(),
      privateUiTraces(BANNER, env.VITE_APP_GIT_SHA, env.VITE_APP_GIT_NAME),
    ],
  }
})
