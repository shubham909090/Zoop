import { build } from 'esbuild';
import { readFileSync, cpSync, writeFileSync, chmodSync, mkdirSync } from 'node:fs';
const base = JSON.parse(readFileSync('package.json', 'utf8')).version;
const version = process.argv.includes('--source')
  ? base + '-source.0'
  : process.env.ZOOP_CLI_OUT
    ? '0.7.0-dev.8'
    : base;
const out = process.env.ZOOP_CLI_OUT || 'release/cli';
mkdirSync(out, { recursive: true });
await build({
  plugins: [
    {
      name: 'client-version',
      setup(b) {
        b.onLoad({ filter: /package\.json$/ }, ({ path }) =>
          path === process.cwd() + '/package.json'
            ? { loader: 'json', contents: JSON.stringify({ version }) }
            : undefined,
        );
      },
    },
  ],
  entryPoints: ['src/agent/nodeClient.ts'],
  platform: 'node',
  external: ['@roamhq/wrtc', '@number0/iroh', 'agent-desktop/*'],
  target: 'node22',
  format: 'cjs',
  bundle: true,
  outfile: out + '/pairkite.cjs',
  banner: { js: '#!/usr/bin/env node' },
  define: {'process.env.WS_NO_BUFFER_UTIL':'true','process.env.WS_NO_UTF_8_VALIDATE':'true', PAIRKITE_GUIDE: JSON.stringify(readFileSync('skills/pairkite/SKILL.md', 'utf8')) },
});
chmodSync(out + '/pairkite.cjs', 0o755);
cpSync('LICENSE', out + '/LICENSE');
cpSync('cli/README.md', out + '/README.md');
writeFileSync(
  out + '/package.json',
  JSON.stringify(
    {
      name: '@pairkite/cli',
      version,
      description: 'Zoop CLI for attended peer-to-peer computer use, local testing and MCP',
      bin: { zoop: 'pairkite.cjs', windowharbor: 'pairkite.cjs', pairkite: 'pairkite.cjs' },
      main: 'pairkite.cjs',
      engines: { node: '>=22' },
      license: 'MIT',
      optionalDependencies: { '@roamhq/wrtc': '0.10.0', '@number0/iroh': '1.2.0', 'agent-desktop': '1.4.1' },
      repository: 'github:shubham909090/Zoop',
      files: ['pairkite.cjs', 'README.md', 'LICENSE'],
    },
    null,
    2,
  ) + '\n',
);
