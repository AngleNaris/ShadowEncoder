import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { verifyFfmpegDirectory } from './verify-ffmpeg.mjs';

const appRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const repoRoot = resolve(appRoot, '..');
const pkg = JSON.parse(readFileSync(resolve(appRoot, 'package.json'), 'utf8'));
const tauriConf = JSON.parse(
  readFileSync(resolve(appRoot, 'src-tauri', 'tauri.conf.json'), 'utf8'),
);
const cargoToml = readFileSync(resolve(appRoot, 'src-tauri', 'Cargo.toml'), 'utf8');
const cargoVerMatch = cargoToml.match(/^version\s*=\s*"([^"]+)"/m);

if (!cargoVerMatch || pkg.version !== tauriConf.version || pkg.version !== cargoVerMatch[1]) {
  throw new Error(
    `版本号不一致: package.json=${pkg.version}, tauri.conf.json=${tauriConf.version}, Cargo.toml=${cargoVerMatch?.[1]}`,
  );
}

const version = pkg.version;
const cargoTargetDirectory = process.env.CARGO_TARGET_DIR
  ? resolve(appRoot, process.env.CARGO_TARGET_DIR)
  : resolve(appRoot, 'src-tauri', 'target');
const releaseRoot = resolve(cargoTargetDirectory, 'release');
const outDir = resolve(
  process.argv[2] ?? resolve(releaseRoot, 'bundle', 'manager'),
);
const releasePack = resolve(
  repoRoot,
  '..',
  'shadowstarter',
  'src-tauri',
  'target',
  'release',
  'shadow-pack.exe',
);
const debugPack = resolve(
  repoRoot,
  '..',
  'shadowstarter',
  'src-tauri',
  'target',
  'debug',
  'shadow-pack.exe',
);
const shadowPack =
  process.env.SHADOW_PACK_EXE || (existsSync(releasePack) ? releasePack : debugPack);

if (!existsSync(shadowPack)) {
  throw new Error(`找不到 shadow-pack.exe: ${shadowPack}`);
}

const files = [
  [resolve(releaseRoot, 'shadowencoder.exe'), 'app/ShadowEncoder.exe'],
  [resolve(releaseRoot, 'shadowencoder-cli.exe'), 'app/shadowencoder-cli.exe'],
  [resolve(releaseRoot, 'ffmpeg.exe'), 'app/ffmpeg.exe'],
  [resolve(releaseRoot, 'ffprobe.exe'), 'app/ffprobe.exe'],
  [resolve(releaseRoot, 'libmpv-2.dll'), 'app/libmpv-2.dll'],
  [resolve(repoRoot, 'LICENSE'), 'app/LICENSE'],
  [resolve(repoRoot, 'THIRD_PARTY_NOTICES.md'), 'app/THIRD_PARTY_NOTICES.md'],
];

for (const [src] of files) {
  if (!existsSync(src)) {
    throw new Error(`缺少 Manager 打包输入文件: ${src}`);
  }
}

verifyFfmpegDirectory(releaseRoot, 'Manager 打包输入');

const gitHead =
  spawnSync('git', ['-C', repoRoot, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).stdout?.trim() ||
  'local';

const stage = mkdtempSync(resolve(tmpdir(), 'shadowencoder-mgr-'));
try {
  mkdirSync(resolve(stage, 'app'), { recursive: true });
  for (const [src, rel] of files) {
    copyFileSync(src, resolve(stage, rel));
  }

  // Headless probe smoke check directly from staged payload outside repo!
  const probe = spawnSync(resolve(stage, 'app', 'ShadowEncoder.exe'), ['--shadow-self-test', '--json'], {
    cwd: resolve(stage, 'app'),
    encoding: 'utf8',
    windowsHide: true,
  });
  if (probe.status !== 0) {
    throw new Error(`ShadowEncoder 自检探针失败 (${probe.status}): ${probe.stdout} ${probe.stderr}`);
  }
  const report = JSON.parse(probe.stdout.trim());
  if (!report.ok || report.productId !== 'shadowencoder' || report.version !== version) {
    throw new Error(`自检 JSON 校验失败: ${probe.stdout.trim()}`);
  }
  console.log(`[shadowencoder] staged self-test OK: ${probe.stdout.trim()}`);

  mkdirSync(outDir, { recursive: true });
  const pack = spawnSync(
    shadowPack,
    [
      'pack',
      '--product',
      'shadowencoder',
      '--version',
      version,
      '--package',
      'app',
      '--label',
      '主程序',
      '--input',
      stage,
      '--license',
      'app/LICENSE',
      '--commit',
      gitHead,
      '--out',
      outDir,
    ],
    { stdio: 'inherit' },
  );
  if (pack.status !== 0) {
    throw new Error(`shadow-pack 失败 (exit=${pack.status})`);
  }
} finally {
  rmSync(stage, { recursive: true, force: true });
}
