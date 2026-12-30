import { build } from 'esbuild';
import { readFileSync, cpSync, writeFileSync, chmodSync, mkdirSync } from 'node:fs';
const base = JSON.parse(readFileSync('package.json', 'utf8')).version;
const version = process.argv.includes('--source')
  ? base + '-source.0'
  : process.env.ZOOP_CLI_OUT
    ? readFileSync('rust/Cargo.toml', 'utf8').match(/^version="([^"]+)"/m)[1]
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
  minify: true,
  legalComments: 'none',
  outfile: out + '/pairkite.cjs',
  banner: { js: '#!/usr/bin/env node' },
  define: {'process.env.WS_NO_BUFFER_UTIL':'true','process.env.WS_NO_UTF_8_VALIDATE':'true', PAIRKITE_GUIDE: JSON.stringify(readFileSync('skills/pairkite/SKILL.md', 'utf8')), ZOOP_GUIDE_MORE: JSON.stringify(readFileSync('skills/pairkite/more.md', 'utf8')) },
});
chmodSync(out + '/pairkite.cjs', 0o755);
cpSync('LICENSE', out + '/LICENSE');
cpSync('cli/README.md', out + '/README.md');
writeFileSync(
  out + '/package.json',
  JSON.stringify(
    {
      name: '@zoophq/cli',
      version,
      description: 'One AI, all your computers: your agent opens, clicks and types on your linked Macs and PCs, over MCP or the command line. Works with Claude Code, Codex and small local models',
      keywords: ['computer-use', 'mcp', 'mcp-server', 'remote-control', 'peer-to-peer', 'local-llm', 'ollama', 'lm-studio', 'open-source-models', 'small-language-models', 'qwen', 'llama', 'gemma', 'claude', 'claude-code', 'codex', 'ai-agents', 'agent', 'desktop-automation', 'gui-agent', 'remote-desktop', 'accessibility', 'macos', 'windows', 'cli'],
      homepage: 'https://getzoop.vercel.app/',
      bugs: 'https://github.com/shubham909090/Zoop/issues',
      mcpName: 'io.github.shubham909090/zoop',
      bin: { zoop: 'pairkite.cjs' },
      main: 'pairkite.cjs',
      engines: { node: '>=22' },
      license: 'MIT',
      // Only for running without the app (join, peer, here). npm does not install optional peers.
      peerDependencies: { '@roamhq/wrtc': '0.10.0', '@number0/iroh': '1.2.0', 'agent-desktop': '1.4.1' },
      peerDependenciesMeta: { '@roamhq/wrtc': { optional: true }, '@number0/iroh': { optional: true }, 'agent-desktop': { optional: true } },
      repository: { type: 'git', url: 'git+https://github.com/shubham909090/Zoop.git' },
      publishConfig: { access: 'public' },
      files: ['pairkite.cjs', 'README.md', 'LICENSE'],
    },
    null,
    2,
  ) + '\n',
);
