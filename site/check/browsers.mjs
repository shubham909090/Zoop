// Opens the site in one browser engine, rolls down it and says whether the marble run came up.
//   node browsers.mjs chromium|firefox|webkit [URL]
import * as pw from 'playwright'
const [name, url = 'https://getzoop.vercel.app/?3d'] = process.argv.slice(2)
const browser = await pw[name].launch({ args: name === 'chromium' ? ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'] : [], firefoxUserPrefs: { 'webgl.force-enabled': true, 'webgl.disabled': false } })
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } })
const log = []
page.on('console', (m) => ['error', 'warning'].includes(m.type()) && log.push(m.text()))
page.on('pageerror', (e) => log.push('PAGE ERROR ' + e))
await page.goto(url, { waitUntil: 'load' })
await page.waitForTimeout(12000)
await page.screenshot({ path: `${process.platform}-${name}-0.png` })
await page.evaluate(() => { document.querySelector('.coil').scrollIntoView({ block: 'center', behavior: 'instant' }) })
await page.waitForTimeout(5000)
await page.screenshot({ path: `${process.platform}-${name}-1.png` })
const got = await page.evaluate(() => ({ mode: document.documentElement.className || 'flat', ready: 'ready' in document.documentElement.dataset, overflow: document.documentElement.scrollWidth > innerWidth }))
console.log(process.platform, name, browser.version(), JSON.stringify(got), log.slice(0, 5).join(' | ').slice(0, 900))
await browser.close()
// A browser without WebGL 2 shows the flat page, and that is fine too. Half a page is not.
process.exitCode = got.overflow || (got.mode === 'gl' && !got.ready) || log.some((l) => l.startsWith('PAGE ERROR')) ? 1 : 0
