import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import os from 'node:os'
import { fileURLToPath } from 'node:url'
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
  assert.match(xml, /<Identity\s+Name="LuminaDock"/, 'Identity Name must be LuminaDock')
  assert.match(xml, /ProcessorArchitecture="x64"/, 'Must target x64')
  assert.match(xml, /Version="0\.1\.6\.0"/, 'Version must match Cargo.toml 0.1.6')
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

test('MSIX staging generates complete package tree without PowerShell', () => {
  const tempStaging = path.join(os.tmpdir(), `lumen-msix-test-${Date.now()}`)
  try {
    stageMsix(root, tempStaging)

    assert.ok(fs.existsSync(path.join(tempStaging, 'AppxManifest.xml')), 'AppxManifest.xml must be staged')
    assert.ok(fs.existsSync(path.join(tempStaging, 'assets', 'StoreLogo.png')), 'StoreLogo.png must be staged')
    assert.ok(fs.existsSync(path.join(tempStaging, 'assets', 'Square44x44Logo.png')), 'Square44x44Logo.png must be staged')
    assert.ok(fs.existsSync(path.join(tempStaging, 'assets', 'Square150x150Logo.png')), 'Square150x150Logo.png must be staged')
    assert.ok(fs.existsSync(path.join(tempStaging, 'assets', 'Wide310x150Logo.png')), 'Wide310x150Logo.png must be staged')
    assert.ok(fs.existsSync(path.join(tempStaging, 'assets', 'SplashScreen.png')), 'SplashScreen.png must be staged')
    assert.ok(fs.existsSync(path.join(tempStaging, 'resources')), 'resources must be staged')
    assert.ok(!fs.existsSync(path.join(tempStaging, 'resources', 'AppxManifest.xml')), 'AppxManifest.xml should not be duplicated inside resources/')
    assert.ok(fs.existsSync(path.join(tempStaging, 'widgets')), 'widgets must be staged')
    for (const w of ['calendar', 'clock', 'controls', 'launcher', 'music', 'notes']) {
      assert.ok(fs.existsSync(path.join(tempStaging, 'widgets', w, 'widget.json')), `widget.json for ${w} must be staged`)
    }
  } finally {
    fs.rmSync(tempStaging, { recursive: true, force: true })
  }
})

test('MSIX staging validates binary presence when stageOnly is false', () => {
  const dummyRoot = path.join(os.tmpdir(), `lumen-dummy-${Date.now()}`)
  const dummyStaging = path.join(os.tmpdir(), `lumen-dummy-staging-${Date.now()}`)
  fs.mkdirSync(path.join(dummyRoot, 'packaging'), { recursive: true })
  fs.copyFileSync(path.join(root, 'packaging', 'AppxManifest.xml'), path.join(dummyRoot, 'packaging', 'AppxManifest.xml'))

  assert.throws(
    () => stageMsix(dummyRoot, dummyStaging, { stageOnly: false }),
    /Cannot package MSIX: lumen\.exe not found/
  )

  fs.rmSync(dummyRoot, { recursive: true, force: true })
  fs.rmSync(dummyStaging, { recursive: true, force: true })
})
