import fs from 'node:fs'
import path from 'node:path'
import { execFileSync, spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { generateAllAssets } from './generate-assets.mjs'

/**
 * Find MakeAppx.exe and SignTool.exe in Windows Kits 10 or PATH.
 */
export function findWindowsSdkTool(toolName) {
  // Check PATH first
  const envPath = process.env.PATH || ''
  for (const dir of envPath.split(path.delimiter)) {
    const candidate = path.join(dir, toolName)
    if (fs.existsSync(candidate)) return candidate
  }

  // Search standard Windows Kits 10 bin directory
  const kitsRoot = 'C:\\Program Files (x86)\\Windows Kits\\10\\bin'
  if (fs.existsSync(kitsRoot)) {
    const versions = fs.readdirSync(kitsRoot)
      .filter(v => /^10\./.test(v))
      .sort((a, b) => b.localeCompare(a, undefined, { numeric: true }))

    for (const ver of versions) {
      const x64Tool = path.join(kitsRoot, ver, 'x64', toolName)
      if (fs.existsSync(x64Tool)) return x64Tool
    }
  }

  return null
}

/**
 * Stage all files required for the MSIX package.
 */
export function stageMsix(root, stagingDir, options = {}) {
  if (fs.existsSync(stagingDir)) {
    fs.rmSync(stagingDir, { recursive: true, force: true })
  }
  fs.mkdirSync(stagingDir, { recursive: true })

  // 1. Locate lumen.exe binary
  const releaseExe = path.join(root, 'native-dock', 'target', 'release', 'lumen.exe')
  const debugExe = path.join(root, 'native-dock', 'target', 'debug', 'lumen.exe')
  let binarySource = null

  if (fs.existsSync(releaseExe)) {
    binarySource = releaseExe
  } else if (fs.existsSync(debugExe)) {
    binarySource = debugExe
  }

  if (binarySource) {
    fs.copyFileSync(binarySource, path.join(stagingDir, 'lumen.exe'))
    console.log(`Staged binary: ${path.basename(binarySource)} -> staging/lumen.exe`)
  } else {
    if (!options.stageOnly) {
      throw new Error('Cannot package MSIX: lumen.exe not found in release or debug targets. Run "cargo build --release --manifest-path native-dock/Cargo.toml" first.')
    }
    console.warn('Warning: lumen.exe not found in release or debug targets. Building release binary is recommended before packaging.')
  }

  // 2. Stage AppxManifest.xml
  const manifestSource = path.join(root, 'packaging', 'AppxManifest.xml')
  if (fs.existsSync(manifestSource)) {
    fs.copyFileSync(manifestSource, path.join(stagingDir, 'AppxManifest.xml'))
    console.log('Staged AppxManifest.xml')
  } else {
    throw new Error(`Missing AppxManifest.xml at ${manifestSource}`)
  }

  // 3. Ensure Store Assets exist and stage them
  const assetsStaging = path.join(stagingDir, 'assets')
  fs.mkdirSync(assetsStaging, { recursive: true })
  generateAllAssets([assetsStaging, path.join(root, 'packaging', 'assets'), path.join(root, 'resources', 'assets')])

  // 4. Stage resources
  const resStaging = path.join(stagingDir, 'resources')
  fs.mkdirSync(resStaging, { recursive: true })
  const resDir = path.join(root, 'resources')
  if (fs.existsSync(resDir)) {
    for (const item of fs.readdirSync(resDir)) {
      if (item === 'AppxManifest.xml' || item === 'assets') continue
      const src = path.join(resDir, item)
      if (fs.statSync(src).isFile()) {
        fs.copyFileSync(src, path.join(resStaging, item))
      }
    }
  }

  // 5. Stage widgets
  const widgetsStaging = path.join(stagingDir, 'widgets')
  fs.mkdirSync(widgetsStaging, { recursive: true })
  const widgetsDir = path.join(root, 'widgets')
  if (fs.existsSync(widgetsDir)) {
    for (const widgetName of fs.readdirSync(widgetsDir)) {
      const widgetPath = path.join(widgetsDir, widgetName)
      if (fs.statSync(widgetPath).isDirectory()) {
        const targetWidget = path.join(widgetsStaging, widgetName)
        fs.mkdirSync(targetWidget, { recursive: true })
        const jsonPath = path.join(widgetPath, 'widget.json')
        if (fs.existsSync(jsonPath)) {
          fs.copyFileSync(jsonPath, path.join(targetWidget, 'widget.json'))
        }
      }
    }
  }

  console.log(`MSIX staging completed at: ${stagingDir}`)
}

/**
 * Package MSIX using MakeAppx.exe.
 */
export function packageMsix(options = {}) {
  const root = options.root || path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
  const stagingDir = options.stagingDir || path.join(root, 'packaging', 'staging')
  const outputMsix = options.output || path.join(root, 'packaging', 'LuminaDock-0.1.6-x64.msix')

  console.log('=== LuminaDock MSIX Packaging Pipeline ===')
  console.log(`Root: ${root}`)

  // 1. Stage files
  stageMsix(root, stagingDir, options)

  if (options.stageOnly) {
    console.log('Staging only requested; skipping MakeAppx.')
    return { success: true, staged: stagingDir }
  }

  // 2. Find MakeAppx.exe
  const makeAppx = findWindowsSdkTool('makeappx.exe')
  if (!makeAppx) {
    throw new Error('makeappx.exe not found. Please ensure Windows 10/11 SDK is installed.')
  }
  console.log(`Found MakeAppx: ${makeAppx}`)

  // 3. Ensure output directory exists
  fs.mkdirSync(path.dirname(outputMsix), { recursive: true })
  if (fs.existsSync(outputMsix)) {
    fs.rmSync(outputMsix, { force: true })
  }

  // 4. Run MakeAppx pack /d <stagingDir> /p <outputMsix> /nv /o
  console.log(`Packing MSIX to ${outputMsix}...`)
  const packArgs = ['pack', '/d', stagingDir, '/p', outputMsix, '/nv', '/o']
  const packResult = spawnSync(makeAppx, packArgs, { stdio: 'inherit' })

  if (packResult.status !== 0) {
    throw new Error(`MakeAppx failed with exit code ${packResult.status}`)
  }

  console.log(`\nSuccessfully created MSIX package: ${outputMsix}`)

  // 5. Optional test signing if cert provided
  if (options.cert) {
    const signTool = findWindowsSdkTool('signtool.exe')
    if (signTool) {
      console.log(`Signing MSIX with ${signTool}...`)
      const signArgs = ['sign', '/fd', 'SHA256', '/f', options.cert]
      if (options.password) {
        signArgs.push('/p', options.password)
      }
      signArgs.push(outputMsix)
      const signResult = spawnSync(signTool, signArgs, { stdio: 'inherit' })
      if (signResult.status === 0) {
        console.log('MSIX test signing successful.')
      } else {
        console.warn(`SignTool exited with code ${signResult.status}`)
      }
    }
  }

  return { success: true, packagePath: outputMsix }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2)
  const stageOnly = args.includes('--stage-only')
  const certIdx = args.indexOf('--cert')
  const cert = certIdx !== -1 ? args[certIdx + 1] : undefined
  const passIdx = args.indexOf('--password')
  const password = passIdx !== -1 ? args[passIdx + 1] : undefined
  const outIdx = args.indexOf('--output')
  const output = outIdx !== -1 ? args[outIdx + 1] : undefined
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')

  try {
    packageMsix({ root, stageOnly, cert, password, output })
  } catch (err) {
    console.error(`Packaging failed: ${err.message}`)
    process.exit(1)
  }
}
