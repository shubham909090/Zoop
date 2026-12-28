#!/bin/bash
# Puts site/public on Vercel (getzoop.vercel.app) and the same files on the gh-pages branch.
# Needs a login: npx vercel login. Run from anywhere: bash site/publish.sh
set -euo pipefail
cd "$(dirname "$0")/public"
npx -y vercel@latest link --yes --project getzoop --scope kumpanio-techs-projects >/dev/null 2>&1
rm -f .env.local # holds a token, and the site does not need it
npx -y vercel@latest deploy --prod --yes --scope kumpanio-techs-projects >/dev/null
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
git clone -q --depth 1 -b gh-pages "$(git remote get-url origin)" "$work/pages"
(cd "$work/pages" && git rm -rq . && touch .nojekyll)
rsync -a --exclude vercel.json --exclude .gitignore --exclude .vercel ./ "$work/pages/"
cd "$work/pages"
sed -i '' 's#href="/styles.css"#href="/Zoop/styles.css"#; s#href="/"#href="/Zoop/"#' 404.html
git add -A
git diff --cached --quiet || { git -c user.name="$(git -C "$OLDPWD" config user.name)" -c user.email="$(git -C "$OLDPWD" config user.email)" commit -qm "The website, from site/public"; git push -q origin gh-pages; }
curl -sfo /dev/null https://getzoop.vercel.app/ && echo "Live: https://getzoop.vercel.app"
