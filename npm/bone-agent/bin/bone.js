#!/usr/bin/env node

const { spawn, spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const packages = {
  'linux-x64': 'bone-agent-linux-x64',
  'linux-arm64': 'bone-agent-linux-arm64',
  'darwin-x64': 'bone-agent-darwin-x64',
  'darwin-arm64': 'bone-agent-darwin-arm64',
  'win32-x64': 'bone-agent-windows-x64'
};

const key = `${process.platform}-${process.arch}`;
const packageName = packages[key];
const args = process.argv.slice(2);

if (!packageName) {
  console.error(`bone-agent does not support ${key}`);
  process.exit(1);
}

if (args[0] === 'update') {
  console.log('Updating bone through npm...');
  const npm = process.platform === 'win32' ? 'npm.cmd' : 'npm';
  const shell = process.platform === 'win32';
  const update = spawnSync(npm, ['install', '-g', 'bone-agent@latest', '--loglevel=error'], {
    stdio: 'inherit',
    shell
  });
  if (update.error) {
    console.error(update.error.message);
    process.exit(1);
  }
  const root = spawnSync(npm, ['root', '-g'], { encoding: 'utf8', shell }).stdout?.trim() ?? '';
  if (update.status !== 0 && root) {
    try {
      fs.accessSync(root, fs.constants.W_OK);
    } catch {
      console.error(`npm can't write to ${root}; run \`npm i -g bone-agent@latest\` ${process.platform === 'win32' ? 'from an Administrator terminal' : 'with sudo'} or set an npm prefix you own: https://docs.npmjs.com/resolving-eacces-permissions-errors-when-installing-packages-globally`);
    }
  } else if (root) {
    console.log(`bone ${require(path.join(root, 'bone-agent', 'package.json')).version} is installed; restart any open bone to use it.`);
    if (process.platform === 'win32' || require('./desktop').installed()) {
      spawnSync(process.execPath, [path.join(root, 'bone-agent', 'bin', 'bone.js'), 'desktop', '--refresh'], { stdio: ['ignore', 'ignore', 'inherit'] });
    }
  }
  process.exit(update.status ?? 1);
}

let packageJson;
try {
  packageJson = require.resolve(`${packageName}/package.json`);
} catch {
  console.error(`Missing native package ${packageName}. Try reinstalling bone-agent.`);
  process.exit(1);
}

function shadow(from, version) {
  const base = path.join(process.env.LOCALAPPDATA || path.join(os.homedir(), 'AppData', 'Local'), 'bone-agent', 'node_modules');
  const dir = path.join(base, version);
  try {
    fs.mkdirSync(dir, { recursive: true });
    for (const name of fs.readdirSync(from)) {
      const src = path.join(from, name);
      const dest = path.join(dir, name);
      if (fs.existsSync(dest) && fs.statSync(dest).size === fs.statSync(src).size) continue;
      fs.copyFileSync(src, `${dest}.part`);
      fs.renameSync(`${dest}.part`, dest);
    }
  } catch {
    return from;
  }
  for (const old of fs.readdirSync(base)) {
    if (old === version) continue;
    try {
      fs.rmSync(path.join(base, old), { recursive: true, force: true });
    } catch {}
  }
  return dir;
}

const nativeDir = path.dirname(packageJson);
const binDir = process.platform === 'win32'
  ? shadow(path.join(nativeDir, 'bin'), require(packageJson).version)
  : path.join(nativeDir, 'bin');
const guiExe = process.platform === 'win32' ? 'bone-gui.exe' : 'bone-gui';
const guiBin = path.join(binDir, guiExe);
const gui = args.includes('--gui') || args[0] === 'desktop';
if (gui && !fs.existsSync(guiBin)) {
  console.error(`This bone-agent install has no desktop GUI (${guiBin}). Try reinstalling bone-agent.`);
  process.exit(1);
}

if (args[0] === 'desktop') {
  const desktop = require('./desktop');
  const remove = args.includes('--remove');
  if (args.includes('--refresh') && process.platform !== 'win32' && !desktop.installed()) process.exit(0);
  try {
    console.log(desktop.run(guiBin, path.join(nativeDir, 'share'), require('../package.json').version, remove, args.includes('--refresh')));
  } catch (e) {
    console.error(`bone desktop: ${e.message}`);
    process.exit(1);
  }
  process.exit(0);
}

if (gui) {
  const dir = process.env.BONE_CONFIG_DIR || path.join(os.homedir(), '.bone');
  fs.mkdirSync(dir, { recursive: true });
  const log = path.join(dir, 'gui-stderr.log');
  const errors = fs.openSync(log, fs.existsSync(log) && fs.statSync(log).size > 1 << 20 ? 'w' : 'a');
  const start = fs.fstatSync(errors).size;
  const child = spawn(guiBin, args, {
    detached: true,
    stdio: ['ignore', 'ignore', errors],
    env: { ...process.env, BONE_INSTALL_KIND: 'npm' }
  });
  fs.closeSync(errors);
  child.on('error', (e) => {
    console.error(e.message);
    process.exit(1);
  });
  child.on('exit', (code, signal) => {
    if (code === 0) process.exit(0);
    console.error(fs.readFileSync(log).subarray(start).toString('utf8').trim() || `bone-gui exited with ${code ?? signal}`);
    process.exit(1);
  });
  setTimeout(() => {
    child.unref();
    if (!require('./desktop').installed()) {
      console.log(`Opening the desktop app. Run \`bone desktop\` to add it to ${require('./desktop').where()}.`);
    }
    process.exit(0);
  }, 1500);
  return;
}

const exe = process.platform === 'win32' ? 'bone.exe' : 'bone';
const bin = path.join(binDir, exe);
const result = spawnSync(bin, args, {
  stdio: 'inherit',
  env: { ...process.env, BONE_INSTALL_KIND: 'npm' }
});

if (result.error) {
  console.error(result.error.message);
  process.exit(1);
}

process.exit(result.status ?? 1);
