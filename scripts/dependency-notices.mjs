import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { basename, dirname, join, resolve } from 'node:path'

const root = resolve(import.meta.dirname, '..')
const output = join(root, 'third-party', 'generated')
const blobs = join(output, 'texts')
mkdirSync(blobs, { recursive: true })

const noticeName = /^(licen[cs]e|copying|copyright|notice|unlicense|authors|legal|third[-_ ]party)([._ -].*)?$/i
const cargoMetadata = JSON.parse(execFileSync('cargo', [
  'metadata', '--locked', '--manifest-path', 'src-tauri/Cargo.toml',
  '--format-version', '1', '--filter-platform', 'x86_64-pc-windows-msvc',
], { cwd: root, encoding: 'utf8', maxBuffer: 32 * 1024 * 1024 }))

const crates = cargoMetadata.packages.filter(({ source }) => source !== null).map(pkg => ({
  ecosystem: 'Cargo',
  name: pkg.name,
  version: pkg.version,
  license: pkg.license,
  url: pkg.repository ?? `https://crates.io/crates/${pkg.name}/${pkg.version}`,
  path: dirname(pkg.manifest_path),
  licenseFile: pkg.license_file,
}))

const npmLock = JSON.parse(readFileSync(join(root, 'package-lock.json'), 'utf8'))
const npm = Object.entries(npmLock.packages)
  .filter(([name]) => name.startsWith('node_modules/') && existsSync(join(root, name, 'package.json')))
  .map(([name]) => {
    const path = join(root, name)
    const pkg = JSON.parse(readFileSync(join(path, 'package.json'), 'utf8'))
    return {
      ecosystem: 'npm', name: pkg.name, version: pkg.version,
      license: typeof pkg.license === 'string' ? pkg.license : (pkg.license?.type ?? null),
      url: `https://www.npmjs.com/package/${pkg.name}/v/${pkg.version}`, path, licenseFile: null,
    }
  })

const index = [...crates, ...npm].map(({ path, licenseFile, ...pkg }) => {
  const names = readdirSync(path, { withFileTypes: true })
    .filter(entry => entry.isFile() && noticeName.test(entry.name))
    .map(entry => entry.name)
  if (licenseFile && existsSync(resolve(path, licenseFile)) && !names.includes(licenseFile)) names.push(licenseFile)
  const texts = names.sort().map(name => {
    const input = resolve(path, name)
    const hash = createHash('sha256').update(readFileSync(input)).digest('hex')
    const target = `${hash.slice(0, 24)}-${basename(name)}.txt`
    copyFileSync(input, join(blobs, target))
    return { name: basename(name), path: `texts/${target}` }
  })
  return { ...pkg, texts }
})
index.sort((left, right) => `${left.ecosystem}:${left.name}:${left.version}`.localeCompare(
  `${right.ecosystem}:${right.name}:${right.version}`, 'en',
))
writeFileSync(join(output, 'inventory.json'), `${JSON.stringify(index, null, 2)}\n`)
const lines = index.map(pkg => {
  const links = pkg.texts.map(({ name, path }) => `[${name}](${path})`).join(', ')
  return `| ${pkg.ecosystem} | [${pkg.name} ${pkg.version}](${pkg.url}) | ${pkg.license ?? 'See upstream license file'} | ${links || 'See package source'} |`
})
writeFileSync(join(output, 'LICENSES.md'),
  ['# Dependency licenses', '', '| Registry | Package | License | Included texts |',
    '| --- | --- | --- | --- |', ...lines, ''].join('\n'))
console.log(`Collected dependency notices for ${index.length} packages.`)
