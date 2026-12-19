import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { createServer } from 'node:http';

const { GITHUB_REPOSITORY: repo, VAGFLASH_TO: version } = process.env;
const assetPath = name => join(process.env.RUNNER_TEMP, 'next', name);
const manifest = JSON.parse(readFileSync(assetPath('latest.json'), 'utf8'));
assert.equal(manifest.version, version);
const mac = 'VAG-Flash.app.tar.gz';
const windows = 'VAG-Flash-setup.exe';
const file = process.platform === 'win32' ? windows : mac;
const bytes = readFileSync(assetPath(file));
const signature = readFileSync(assetPath(file + '.sig'), 'utf8').trim();

// The Windows updater exits as soon as it starts NSIS. Run outside Cargo's
// process tree so the installer can finish after the test process exits.
const build = execFileSync('cargo', [
  'test', '--locked', '-p', 'vagflash-app', '--lib', '--no-run', '--message-format=json'
], { encoding: 'utf8', maxBuffer: 32 * 1024 * 1024, stdio: ['ignore', 'pipe', 'inherit'] });
const binaries = build.trim().split('\n').map(line => JSON.parse(line))
  .filter(event => event.target?.name === 'vagflash_app' && event.profile?.test && event.executable);
assert.equal(binaries.length, 1);

// Draft assets need authentication. Only the loopback fixture replaces their URLs.
const server = createServer((req, res) => {
  if (req.url === '/latest.json') res.end(JSON.stringify(manifest));
  else if (req.url === '/' + file) res.end(bytes);
  else res.writeHead(404).end();
});
server.listen(0, '127.0.0.1');
await once(server, 'listening');
try {
  const { port } = server.address();
  for (const [platform, name] of Object.entries({
    'darwin-aarch64': mac, 'darwin-x86_64': mac, 'windows-x86_64': windows
  })) {
    const asset = manifest.platforms[platform];
    assert.equal(asset.url, `https://github.com/${repo}/releases/download/v${version}/${name}`);
    if (name === file) assert.equal(asset.signature, signature);
    asset.url = `http://127.0.0.1:${port}/${name}`;
  }
  const test = spawn(binaries[0].executable, [
    'updates::tests::signed_desktop_update', '--ignored', '--exact', '--nocapture'
  ], { stdio: 'inherit', env: { ...process.env, VAGFLASH_TEST_PORT: String(port) } });
  const [code] = await once(test, 'exit');
  assert.equal(code, 0);
} finally {
  server.close();
}
