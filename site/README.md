# The website

https://getzoop.vercel.app, also at https://shubham909090.github.io/Zoop/

- `public/` is the whole site: plain HTML, CSS and one script. No framework, no build step.
- `engine/` is the marble run in [Blood](https://github.com/anomalyco/blood) (0.0.25): the track, the machine, the ball and the marble physics. It becomes `public/run.wasm` and has no imports.
- `public/zoop.js` measures the page, asks the engine for the scene and draws it with WebGL 2. Without WebGL 2 the page is a flat poster with the same words.
- `lilly/` is Lilly the cat, in Blood too: her shape, her poses and her six tricks. It becomes `public/lilly.wasm`. `public/lilly.js` decides when she does what and draws her fur; `public/carve.js` builds her skin in a worker. She loads last, never covers a link for clicks, leaves by herself when you scroll on (scrolling never moves her), keeps still with reduced motion, and "Shoo Lilly" at the bottom sends her away.

Build the engine:

```bash
cd engine
blood check . && blood test
blood build run.root --emit cdylib --target wasm32-unknown-unknown -o ../public/run.wasm
node ../engine-check.mjs   # lays out a page and rolls the ball down, without a browser
cd ../lilly
blood check . && blood test .
blood build lilly.root --emit cdylib --target wasm32-unknown-unknown -o ../public/lilly.wasm
```

Publish: `bash site/publish.sh`. It goes to Vercel, and the same files to the `gh-pages` branch.
