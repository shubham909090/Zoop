// Zoop landing page: small progressive enhancements. The page works without this file.

// Edit these two lines when the npm package goes live.
const NPM_PACKAGE = '@zoophq/cli'
const NPM_LIVE = false

;(function () {
  // npm install command, kept in one place.
  const install = 'npm i -g ' + NPM_PACKAGE
  document.querySelectorAll('[data-npm-install]').forEach((el) => { el.textContent = install })
  if (!NPM_LIVE) document.querySelectorAll('[data-npm-note]').forEach((el) => { el.hidden = false })

  // Put the visitor's platform first. Both downloads stay visible.
  const ua = navigator.userAgentData && navigator.userAgentData.platform
  const platform = (ua || navigator.platform || navigator.userAgent || '').toLowerCase()
  if (platform.includes('win')) {
    document.querySelectorAll('[data-downloads]').forEach((group) => {
      const mac = group.querySelector('[data-os="mac"]')
      const win = group.querySelector('[data-os="win"]')
      if (!mac || !win) return
      mac.classList.replace('btn-mint', 'btn-ghost')
      win.classList.replace('btn-ghost', 'btn-mint')
      group.prepend(win)
    })
  }

  // Copy buttons on command blocks.
  document.querySelectorAll('.cmd').forEach((block) => {
    const button = block.querySelector('.copy')
    const code = block.querySelector('code')
    if (!button || !code || !navigator.clipboard) return
    button.hidden = false
    button.setAttribute('aria-label', 'Copy command')
    button.addEventListener('click', async () => {
      try {
        await navigator.clipboard.writeText(code.textContent.trim())
        button.textContent = 'Copied'
        button.dataset.done = ''
      } catch {
        button.textContent = 'Select and copy'
      }
      setTimeout(() => { button.textContent = 'Copy'; delete button.dataset.done }, 1800)
    })
  })

  // Replay the hero illustration.
  const stage = document.querySelector('.stage')
  const replay = document.querySelector('.replay')
  const still = window.matchMedia('(prefers-reduced-motion: reduce)')
  if (stage && replay && !still.matches) {
    replay.hidden = false
    replay.addEventListener('click', () => {
      stage.classList.remove('play')
      void stage.offsetWidth
      stage.classList.add('play')
    })
  }
})()
