import { readFileSync, writeFileSync, statSync } from 'node:fs';

const { GITHUB_REF_NAME: tag, GITHUB_REPOSITORY: repo, VAGFLASH_UPDATER_PUBLIC_KEY: key } = process.env;
const config = JSON.parse(readFileSync('app/src-tauri/tauri.conf.json', 'utf8'));
if (tag !== 'v' + config.version) throw Error('Tag must match tauri.conf.json');
const ui = JSON.parse(readFileSync('app/ui/package.json', 'utf8'));
const rust = readFileSync('Cargo.toml', 'utf8').match(/^version = "([^"]+)"/m)?.[1];
if (config.version !== ui.version || config.version !== rust) throw Error('Inconsistent desktop versions');
if (process.argv[2] === 'configure') {
  const platform = process.platform === 'win32'
    ? JSON.parse(readFileSync('app/src-tauri/tauri.writer.conf.json', 'utf8')).bundle
    : { macOS: { signingIdentity: '-' } };
  if (!key?.trim()) throw Error('Missing public updater key');
  writeFileSync('app/src-tauri/release.json', JSON.stringify({
    bundle: { ...platform, createUpdaterArtifacts: true },
    plugins: { updater: { pubkey: key.trim() } }
  }));
} else if (process.argv[2] === 'manifest') {
  const asset = name => {
    const signature = readFileSync('dist/' + name + '.sig', 'utf8').trim();
    if (!signature || !statSync('dist/' + name).size) throw Error('Missing updater artifact');
    return {signature, url: 'https://github.com/' + repo + '/releases/download/' + tag + '/' + name};
  };
  const mac = asset('VAG-Flash.app.tar.gz');
  const windows = asset('VAG-Flash-setup.exe');
  writeFileSync('dist/latest.json', JSON.stringify({
    version: config.version, pub_date: new Date().toISOString(),
    platforms: {'darwin-aarch64': mac, 'darwin-x86_64': mac, 'windows-x86_64': windows}
  }, null, 2));
} else throw Error('Expected configure or manifest');
