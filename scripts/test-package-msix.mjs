import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import os from 'node:os'
import { fileURLToPath } from 'node:url'
import { buildRuntimeIcons } from './generate-assets.mjs'
import { findWindowsSdkTool, stageMsix } from './package-msix.mjs'

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')

test('Windows SDK MakeAppx and SignTool discovery', () => {
  const makeAppx = findWindowsSdkTool('makeappx.exe')
  assert.ok(makeAppx, 'makeappx.exe should be found in Windows Kits or PATH')
  assert.ok(fs.existsSync(makeAppx), `Found path must exist: ${makeAppx}`)
  assert.match(makeAppx, /makeappx\.exe$/i)

  const signTool = findWindowsSdkTool('signtool.exe')
  assert.ok(signTool, 'signtool.exe should be found in Windows Kits or PATH')
  assert.ok(fs.existsSync(signTool), `Found path must exist: ${signTool}`)
})

test('AppxManifest.xml Desktop Bridge schema and FullTrust configuration', () => {
  const manifestPath = path.join(root, 'packaging', 'AppxManifest.xml')
  assert.ok(fs.existsSync(manifestPath), 'packaging/AppxManifest.xml must exist')

  const xml = fs.readFileSync(manifestPath, 'utf8')
  assert.match(xml, /<Identity\s+Name="MTDStudio\.LuminaDesktopWidgets"/, 'Identity Name must match Partner Center')
  assert.ok(xml.includes('Publisher="CN=F6CFEAEE-C755-4C7E-BDC5-FD89DA169656"'))
  assert.ok(xml.includes('<PublisherDisplayName>MTD Studio</PublisherDisplayName>'))
  assert.ok(xml.includes('DisplayName="Lumina Desktop Widgets"'))
  assert.ok(xml.includes('<DeviceCapability Name="location" />'))
  assert.match(xml, /ProcessorArchitecture="x64"/, 'Must target x64')
  assert.match(xml, /Version="1\.0\.4\.0"/, 'Version must match Cargo.toml 1.0.4')
  assert.match(xml, /<rescap:Capability\s+Name="runFullTrust"\s*\/>/, 'Must declare runFullTrust restricted capability')
  assert.match(xml, /Executable="lumen\.exe"/, 'Executable must be lumen.exe')
  assert.match(xml, /EntryPoint="Windows\.FullTrustApplication"/, 'EntryPoint must be Windows.FullTrustApplication')
  assert.match(xml, /Square150x150Logo="assets\\Square150x150Logo\.png"/, 'Square150x150Logo must match asset path')
  assert.match(xml, /Square44x44Logo="assets\\Square44x44Logo\.png"/, 'Square44x44Logo must match asset path')
  assert.match(xml, /Wide310x150Logo="assets\\Wide310x150Logo\.png"/, 'Wide310x150Logo must match asset path')
  assert.match(xml, /<Logo>assets\\StoreLogo\.png<\/Logo>/, 'StoreLogo must match asset path')
  assert.match(xml, /SplashScreen\s+Image="assets\\SplashScreen\.png"/, 'SplashScreen must match asset path')
})

test('Store assets exist, have valid PNG signatures and correct dimensions', () => {
  const assetSpecs = [
    { name: 'Square44x44Logo.png', w: 44, h: 44 },
    { name: 'Square150x150Logo.png', w: 150, h: 150 },
    { name: 'Wide310x150Logo.png', w: 310, h: 150 },
    { name: 'StoreLogo.png', w: 50, h: 50 },
    { name: 'SplashScreen.png', w: 620, h: 300 },
  ]

  const checkDirs = [
    path.join(root, 'packaging', 'assets'),
    path.join(root, 'resources', 'assets'),
  ]

  const pngSig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])

  for (const dir of checkDirs) {
    for (const spec of assetSpecs) {
      const p = path.join(dir, spec.name)
      assert.ok(fs.existsSync(p), `Asset ${spec.name} must exist in ${dir}`)

      const buf = fs.readFileSync(p)
      assert.ok(buf.length > 64, `Asset ${spec.name} must have content`)
      assert.deepEqual(buf.subarray(0, 8), pngSig, `${spec.name} must have valid PNG magic signature`)

      // Read dimensions from IHDR chunk
      const w = buf.readUInt32BE(16)
      const h = buf.readUInt32BE(20)
      assert.equal(w, spec.w, `${spec.name} width must be ${spec.w}`)
      assert.equal(h, spec.h, `${spec.name} height must be ${spec.h}`)
    }
  }
})

test('Runtime icon files use the same artwork generator as the Store logos', () => {
  const runtime = buildRuntimeIcons()
  assert.deepEqual(fs.readFileSync(path.join(root, 'resources', 'tray.png')), runtime.tray)
  assert.deepEqual(fs.readFileSync(path.join(root, 'resources', 'lumen.ico')), runtime.executable)
})

test('MSIX staging generates complete package tree without PowerShell', () => {
  const tempStaging = path.join(os.tmpdir(), `lumen-msix-test-${Date.now()}`)
  try {
    stageMsix(root, tempStaging, { stageOnly: true })

    assert.ok(fs.existsSync(path.join(tempStaging, 'AppxManifest.xml')), 'AppxManifest.xml must be staged')
    assert.ok(fs.existsSync(path.join(tempStaging, 'assets', 'StoreLogo.png')), 'StoreLogo.png must be staged')
    assert.ok(fs.existsSync(path.join(tempStaging, 'assets', 'Square44x44Logo.png')), 'Square44x44Logo.png must be staged')
    assert.ok(fs.existsSync(path.join(tempStaging, 'assets', 'Square150x150Logo.png')), 'Square150x150Logo.png must be staged')
    assert.ok(fs.existsSync(path.join(tempStaging, 'assets', 'Wide310x150Logo.png')), 'Wide310x150Logo.png must be staged')
    assert.ok(fs.existsSync(path.join(tempStaging, 'assets', 'SplashScreen.png')), 'SplashScreen.png must be staged')
    assert.ok(fs.existsSync(path.join(tempStaging, 'resources')), 'resources must be staged')
    assert.ok(!fs.existsSync(path.join(tempStaging, 'resources', 'AppxManifest.xml')), 'AppxManifest.xml should not be duplicated inside resources/')
    assert.ok(fs.existsSync(path.join(tempStaging, 'docs', 'PRIVACY.txt')))
    assert.ok(fs.existsSync(path.join(tempStaging, 'widgets', 'weather', 'widget.json')))
    assert.ok(!fs.existsSync(path.join(tempStaging, 'runtime', 'music-bridge.cjs')))
    assert.ok(fs.existsSync(path.join(tempStaging, 'LICENSES', 'THIRD-PARTY-NOTICES.txt')))
    assert.ok(fs.existsSync(path.join(tempStaging, 'widgets')), 'widgets must be staged')
    for (const w of ['battery', 'calendar', 'clock', 'clock-two', 'controls', 'launcher', 'music', 'notes', 'pomodoro', 'sysmon']) {
      assert.ok(fs.existsSync(path.join(tempStaging, 'widgets', w, 'widget.json')), `widget.json for ${w} must be staged`)
    }
  } finally {
    fs.rmSync(tempStaging, { recursive: true, force: true })
  }
})

test('MSIX staging rejects ordinary binaries and stages only the Store release', (t) => {
  const fixture = fs.mkdtempSync(path.join(os.tmpdir(), 'lumen-msix-binary-'))
  t.after(() => fs.rmSync(fixture, { recursive: true, force: true }))
  const dummyRoot = path.join(fixture, 'source')
  const staging = path.join(fixture, 'staging')
  for (const file of ['packaging/AppxManifest.xml', 'LICENSE.txt', 'docs/PRIVACY.txt']) {
    const destination = path.join(dummyRoot, file)
    fs.mkdirSync(path.dirname(destination), { recursive: true })
    fs.copyFileSync(path.join(root, file), destination)
  }
  fs.mkdirSync(path.join(dummyRoot, 'LICENSES'))

  for (const profile of ['release', 'debug']) {
    const binary = path.join(dummyRoot, 'native-dock', 'target', profile, 'lumen.exe')
    fs.mkdirSync(path.dirname(binary), { recursive: true })
    fs.writeFileSync(binary, profile)
  }

  assert.throws(() => stageMsix(dummyRoot, staging), /Store release lumen\.exe not found/)
  assert.ok(!fs.existsSync(staging))
  stageMsix(dummyRoot, staging, { stageOnly: true })
  assert.ok(fs.existsSync(path.join(staging, 'AppxManifest.xml')))
  assert.ok(!fs.existsSync(path.join(staging, 'lumen.exe')))

  const storeExe = path.join(dummyRoot, 'native-dock', 'target', 'store-build', 'release', 'lumen.exe')
  fs.mkdirSync(path.dirname(storeExe), { recursive: true })
  fs.writeFileSync(storeExe, 'store release')
  stageMsix(dummyRoot, staging)
  assert.equal(fs.readFileSync(path.join(staging, 'lumen.exe'), 'utf8'), 'store release')
})
