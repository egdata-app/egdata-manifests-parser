# Epic Games Manifest Parser

A high-performance parser for Epic Games manifest files (`.manifest`, binary and legacy JSON), available as both a Rust library and a Node.js native addon.

## Features

- Parse Epic Games manifest files (`.manifest` binary up to FeatureLevel 24 and legacy JSON)
- Synchronous, asynchronous, buffer, and lightweight summary APIs
- Zero-copy slice parsing with decompression bomb & allocation limits (`ParseOptions`)
- Payload SHA-1 integrity verification (`sha1Verified`)
- Parses `CustomFields`, `ManifestHeader` encryption metadata (`encryptionSecretId`, `encryptionAuthTag`), `ManifestMeta` uninstall fields, `FileManifest` MD5/SHA-256/MIME/flags, `Chunk` v1–v3 encryption/compressed-size/auth-tag fields, and `FEncryptedData` / `FCipherHeader` (`encryptedData`, `isManifestEncrypted`)
- Cross-platform native NAPI-RS bindings (Windows, macOS, Linux, FreeBSD)

## Installation

### Node.js Package

```bash
npm install @egdata/manifests-parser
```

### Rust Library

Add this to your `Cargo.toml`:

```toml
[dependencies]
egdata-manifests-parser = "3.0.0"
```

## Usage

### Node.js

```javascript
import {
    parseManifestSync,
    parseManifestAsync,
    parseManifestBuffer,
    parseManifestBufferAsync,
    parseManifestSummarySync,
    parseManifestBufferSummaryAsync,
} from '@egdata/manifests-parser';

// Full parse (throws/rejects on invalid manifests or SHA-1 mismatch)
const manifest = await parseManifestAsync('path/to/manifest.manifest', {
    verifySha1: true,
    includeChunkInParts: false,
    includeChunkLookup: false,
});

console.log('Format:', manifest.format);
console.log('App name:', manifest.meta?.appName);
console.log('Download size:', manifest.downloadSize);
console.log('Install size:', manifest.installSize);
console.log('Custom fields:', manifest.customFields);

// Fast lightweight summary (skips serializing file/chunk arrays to JS)
const summary = await parseManifestBufferSummaryAsync(buffer);
console.log(summary.chunkCount, summary.fileCount, summary.installTags);
```

### Rust Library

```rust
use egdata_manifests_parser::{load, load_async, parse_buffer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = load("path/to/manifest.manifest")?;
    println!("Version: {}", manifest.header.version);
    println!("Download size: {}", manifest.download_size);
    Ok(())
}
```

## API Reference

### Node.js Functions

- `parseManifestSync(path: string, options?: ParseOptions): Manifest`
- `parseManifestAsync(path: string, options?: ParseOptions): Promise<Manifest>`
- `parseManifestBuffer(buffer: Buffer, options?: ParseOptions): Manifest`
- `parseManifestBufferAsync(buffer: Buffer, options?: ParseOptions): Promise<Manifest>`
- `parseManifestSummarySync(path: string, options?: ParseOptions): ManifestSummary`
- `parseManifestSummaryAsync(path: string, options?: ParseOptions): Promise<ManifestSummary>`
- `parseManifestBufferSummary(buffer: Buffer, options?: ParseOptions): ManifestSummary`
- `parseManifestBufferSummaryAsync(buffer: Buffer, options?: ParseOptions): Promise<ManifestSummary>`

### `ParseOptions`

```typescript
interface ParseOptions {
    verifySha1?: boolean;            // default: true
    maxDecompressedSize?: number;    // default: 256 MiB (268435456)
    includeChunkInParts?: boolean;   // default: false
    includeChunkLookup?: boolean;    // default: false
}
```

## Breaking Changes in v3.0.0

- **`ManifestHeader` v22+ encryption fields:** Renamed `manifestGuid` to `encryptionSecretId` (`FGuid`, `version >= 22`) and replaced `encryptionKeyGuid` with `encryptionAuthTag` (raw 32-char lowercase hex AES-256-GCM auth tag without GUID endian-swapping).
- **`Chunk` encryption & compression fields:** Renamed `chunkKeyGuid` to `encryptionSecretId` (parsed from `ChunkDataList` v1+), and added `dataSizeCompressed` (`v2+`) and `aesAuthTag` (`v3+`).
- **`FEncryptedData` & `FCipherHeader` support:** Added `Manifest.encryptedData` and `isManifestEncrypted` on both `Manifest` and `ManifestSummary` (`FeatureLevel >= 24`).

## Breaking Changes in v2.0.0

- **Proper error throwing/rejecting:** All Node.js functions now throw/reject on errors instead of returning `Error` instances as resolved values.
- **Standard UE `FGuid` byte order:** Binary manifest GUIDs now match standard big-endian UUID formatting (consistent with JSON manifests and Epic CDN URLs).
- **Numeric `Chunk.fileSize`:** `Chunk.fileSize` is now `number` instead of `string`.
- **Opt-in heavy fields:** `ChunkPart.chunk` and `ChunkDataList.chunkLookup` default to `undefined` unless enabled via `ParseOptions` (`ChunkPart.chunkIndex` is always populated).
- **Strict SHA-1 verification by default:** Fails with an error on payload SHA-1 mismatch unless `{ verifySha1: false }` is passed.
- **Minimum Node.js version:** Requires Node.js `>= 20`.

## Development

```bash
pnpm install
pnpm build
pnpm test:run
cargo test
```

## License

This project is licensed under the European Union Public Licence v. 1.2 (EUPL-1.2) - see the [LICENSE](LICENSE) file for details.
