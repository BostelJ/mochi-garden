// Builds the Rust version (native/) as an app: native/target/bundle/Mochi Garden Rust.app. Only
// there: nothing is installed, and the Mochi Garden in /Applications is left alone.
// It is signed with the local certificate when there is one, like `npm run ship`, so macOS keeps
// its permissions from one build to the next (tools/mac-signing-cert.sh); --ad-hoc skips that, and
// with it any question from the keychain.
//   node tools/bundle.mjs [--no-build] [--ad-hoc]
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const native = path.join(root, 'native');
const NAME = 'Mochi Garden Rust';
const EXE = 'mochi-garden-rust';
const CERTIFICATE = 'Mochi Garden Local';

if (process.platform !== 'darwin') {
  console.error('bundle: an .app is only made on a Mac. Elsewhere: cargo build --release in native/.');
  process.exit(1);
}
if (!process.argv.includes('--no-build')) execFileSync('cargo', ['build', '--release', '--locked'], { cwd: native, stdio: 'inherit' });

const built = path.join(native, 'target', 'release', 'mochi-native');
const version = JSON.parse(execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1'], { cwd: native, encoding: 'utf8' })).packages.find((p) => p.name === 'mochi-native').version;
// the oldest macOS the program was built for
const oldest = /minos (\S+)/.exec(execFileSync('xcrun', ['vtool', '-show-build', built], { encoding: 'utf8' }))[1];
const plist = {
  CFBundleName: NAME,
  CFBundleDisplayName: NAME,
  CFBundleIdentifier: 'com.mochigarden.rust', // app.rs IDENTIFIER
  CFBundleExecutable: EXE,
  CFBundleIconFile: 'icon.icns',
  CFBundlePackageType: 'APPL',
  CFBundleInfoDictionaryVersion: '6.0',
  CFBundleDevelopmentRegion: 'en',
  CFBundleShortVersionString: version,
  CFBundleVersion: version,
  LSApplicationCategoryType: 'public.app-category.developer-tools',
  LSMinimumSystemVersion: oldest,
  NSHighResolutionCapable: true,
};
const entries = Object.entries(plist).map(([k, v]) => `  <key>${k}</key>\n  ${v === true ? '<true/>' : `<string>${v}</string>`}\n`).join('');

const app = path.join(native, 'target', 'bundle', `${NAME}.app`);
const inside = (...p) => path.join(app, 'Contents', ...p);
fs.rmSync(app, { recursive: true, force: true });
fs.mkdirSync(inside('MacOS'), { recursive: true });
fs.mkdirSync(inside('Resources'));
fs.copyFileSync(built, inside('MacOS', EXE));
fs.copyFileSync(path.join(root, 'src-tauri', 'icons', 'icon.icns'), inside('Resources', 'icon.icns'));
fs.writeFileSync(
  inside('Info.plist'),
  `<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n<plist version="1.0">\n<dict>\n${entries}</dict>\n</plist>\n`,
);

const local = !process.argv.includes('--ad-hoc') && spawnSync('security', ['find-certificate', '-c', CERTIFICATE], { stdio: 'ignore' }).status === 0;
execFileSync('codesign', ['--force', '--sign', local ? CERTIFICATE : '-', app], { stdio: 'inherit' });
execFileSync('codesign', ['--verify', '--deep', '--strict', app], { stdio: 'inherit' });
console.log(`${app}\n${version}, macOS ${oldest} or later, signed ${local ? `with ${CERTIFICATE}` : 'ad hoc'}`);
