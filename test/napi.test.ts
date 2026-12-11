import { describe, it, expect, beforeAll } from 'vitest';
import { readFileSync, existsSync } from 'fs';
import { join } from 'path';

import {
    parseManifestSync,
    parseManifestAsync,
    parseManifestBuffer,
    parseManifestBufferAsync,
    parseManifestSummarySync,
    parseManifestSummaryAsync,
    parseManifestBufferSummary,
    parseManifestBufferSummaryAsync,
} from '../index.js';

describe('NAPI Manifest Parser v2', () => {
    const manifestPath = join(__dirname, '..', 'test-manifests', 'valid-small.manifest');
    const jsonManifestPath = join(__dirname, '..', 'test-manifests', 'valid-json-format.manifest');
    const reportedManifestPath = join(
        __dirname,
        '..',
        'test-manifests',
        '3C235607C6AE5B1F2B3F3F78393D0EF1.manifest',
    );
    const ds2ManifestPath = join(__dirname, '..', 'test-manifests', 'ds2.manifest');
    const zoetiManifestPath = join(__dirname, '..', 'test-manifests', 'zoeti.manifest');

    let manifestBuffer: Buffer;
    let jsonManifestBuffer: Buffer;

    beforeAll(() => {
        if (!existsSync(manifestPath)) {
            throw new Error(`Manifest file not found at ${manifestPath}`);
        }
        if (!existsSync(jsonManifestPath)) {
            throw new Error(`JSON manifest file not found at ${jsonManifestPath}`);
        }

        manifestBuffer = readFileSync(manifestPath);
        jsonManifestBuffer = readFileSync(jsonManifestPath);
    });

    describe('parseManifestSync', () => {
        it('should parse the reported missing build', () => {
            const result = parseManifestSync(reportedManifestPath);

            expect(result.format).toBe('binary');
            expect(result.sha1Verified).toBe(true);
            expect(result.meta?.appName).toBe('e8d11bd4cb1f49d0a69a52fc09dbac6f');
            expect(result.meta?.buildVersion).toBe('Windows_2.7.0x_Oct3.25');
            expect(result.meta?.buildId).toBe('dfZkkMdXCE6cE9WPm4J0BQ');
            expect(result.chunkList?.elements.length).toBe(42574);
            expect(result.fileList?.fileManifestList.length).toBe(23717);
            expect(result.downloadSize).toBeGreaterThan(0);
            expect(result.installSize).toBeGreaterThan(result.downloadSize);
        });

        it('should parse manifest file synchronously with valid header, meta, chunks, and files', () => {
            const result = parseManifestSync(manifestPath, {
                includeChunkInParts: true,
                includeChunkLookup: true,
            });

            expect(result.format).toBe('binary');
            expect(result.sha1Verified).toBe(true);
            expect(result.customFields).toEqual({});

            const { header, meta, chunkList, fileList } = result;
            expect(header.headerSize).toBe(41);
            expect(header.version).toBe(17);
            expect(header.isCompressed).toBe(true);
            expect(header.isEncrypted).toBe(false);
            expect(header.sha1Hash).toMatch(/^[a-fA-F0-9]{40}$/);

            expect(meta?.appName).toBe('525aa0efd70f4399b9f64bcd2a5b38c7');
            expect(meta?.buildVersion).toBe('1.5.1');
            expect(Array.isArray(meta?.prereqIds)).toBe(true);

            expect(chunkList?.elements.length).toBe(350);
            expect(chunkList?.chunkLookup).toBeDefined();
            const chunk = chunkList!.elements[0];
            expect(chunk.guid).toMatch(/^[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}$/);
            expect(chunk.shaHash).toMatch(/^[a-f0-9]{40}$/);
            expect(chunk.fileSize).toBeTypeOf('number');
            expect(chunkList!.chunkLookup![chunk.guid]).toBe(0);

            expect(fileList?.fileManifestList.length).toBe(126);
            const file = fileList!.fileManifestList[0];
            expect(file.shaHash).toMatch(/^[a-f0-9]{40}$/);
            expect(file.fileSize).toBeTypeOf('number');
            expect(file.isReadOnly).toBeTypeOf('boolean');
            expect(file.isCompressed).toBeTypeOf('boolean');
            expect(file.isUnixExecutable).toBeTypeOf('boolean');
            expect(file.chunkParts[0].chunkIndex).toBeTypeOf('number');
            expect(file.chunkParts[0].chunk?.guid).toBe(file.chunkParts[0].parentGuid);
        });

        it('should omit ChunkPart.chunk and chunkLookup by default', () => {
            const result = parseManifestSync(manifestPath);
            expect(result.chunkList?.chunkLookup).toBeUndefined();
            expect(result.fileList?.fileManifestList[0].chunkParts[0].chunk).toBeUndefined();
        });

        it('should parse v24 encrypted-flagged manifests and v2 file hashes', () => {
            const ds2 = parseManifestSync(ds2ManifestPath);
            expect(ds2.header.headerSize).toBe(73);
            expect(ds2.header.version).toBe(24);
            expect(ds2.header.isEncrypted).toBe(true);
            expect(ds2.header.encryptionSecretId).toBeDefined();
            expect(ds2.header.encryptionAuthTag).toMatch(/^[a-f0-9]{32}$/);
            expect(ds2.isManifestEncrypted).toBe(true);
            expect(ds2.encryptedData).toBeDefined();
            expect(ds2.encryptedData?.ciphertextSize).toBeGreaterThan(0);
            expect(ds2.encryptedData?.cipherHeader?.isEncrypted).toBe(true);
            expect(ds2.chunkList?.elements[0].encryptionSecretId).toBeDefined();
            expect(ds2.chunkList?.elements[0].dataSizeCompressed).toBeTypeOf('number');
            expect(ds2.chunkList?.elements[0].aesAuthTag).toMatch(/^[a-f0-9]{32}$/);
            expect(ds2.fileList?.fileManifestList[0].md5Hash).toMatch(/^[a-f0-9]{32}$/);
            expect(ds2.fileList?.fileManifestList[0].sha256Hash).toMatch(/^[a-f0-9]{64}$/);
            expect(parseManifestSummarySync(ds2ManifestPath).isManifestEncrypted).toBe(true);

            const zoeti = parseManifestSync(zoetiManifestPath);
            expect(zoeti.fileList?.fileManifestList[0].md5Hash).toMatch(/^[a-f0-9]{32}$/);
            expect(zoeti.fileList?.fileManifestList[0].sha256Hash).toMatch(/^[a-f0-9]{64}$/);
            expect(zoeti.fileList?.fileManifestList.some((f) => Boolean(f.mimeType))).toBe(true);
        });

        it('should throw on non-existent file', () => {
            expect(() => parseManifestSync('/non/existent/file.manifest')).toThrow();
        });

        it('should throw on invalid file', () => {
            expect(() => parseManifestSync(__filename)).toThrow();
        });
    });

    describe('parseManifestAsync', () => {
        it('should parse manifest file asynchronously and match sync output', async () => {
            const asyncResult = await parseManifestAsync(manifestPath);
            const syncResult = parseManifestSync(manifestPath);

            expect(asyncResult).toEqual(syncResult);
        });

        it('should reject on non-existent file', async () => {
            await expect(parseManifestAsync('/non/existent/file.manifest')).rejects.toThrow();
        });

        it('should reject on invalid file', async () => {
            await expect(parseManifestAsync(__filename)).rejects.toThrow();
        });
    });

    describe('parseManifestBuffer & parseManifestBufferAsync', () => {
        it('should parse manifest from buffer synchronously and asynchronously', async () => {
            const syncFile = parseManifestSync(manifestPath);
            const syncBuf = parseManifestBuffer(manifestBuffer);
            const asyncBuf = await parseManifestBufferAsync(manifestBuffer);

            expect(syncBuf).toEqual(syncFile);
            expect(asyncBuf).toEqual(syncFile);
        });

        it('should throw/reject on empty or invalid buffer', async () => {
            const emptyBuffer = Buffer.alloc(0);
            const invalidBuffer = Buffer.from('invalid manifest data');

            expect(() => parseManifestBuffer(emptyBuffer)).toThrow();
            expect(() => parseManifestBuffer(invalidBuffer)).toThrow();
            await expect(parseManifestBufferAsync(emptyBuffer)).rejects.toThrow();
            await expect(parseManifestBufferAsync(invalidBuffer)).rejects.toThrow();
        });

        it('should enforce maxDecompressedSize and verifySha1 options', () => {
            expect(() =>
                parseManifestBuffer(manifestBuffer, { maxDecompressedSize: 1024 }),
            ).toThrow(/exceeds limit/);

            const corrupted = Buffer.from(manifestBuffer);
            corrupted[16] ^= 0xff;
            expect(() => parseManifestBuffer(corrupted)).toThrow(/SHA-1 mismatch/);

            const allowed = parseManifestBuffer(corrupted, { verifySha1: false });
            expect(allowed.sha1Verified).toBe(false);
        });
    });

    describe('JSON Manifest Parsing', () => {
        it('should accurately decode blob integers, chunk metadata, and file sizes across all methods', async () => {
            const syncResult = parseManifestSync(jsonManifestPath);
            const asyncResult = await parseManifestAsync(jsonManifestPath);
            const bufferResult = parseManifestBuffer(jsonManifestBuffer);
            const bufferAsyncResult = await parseManifestBufferAsync(jsonManifestBuffer);

            expect(syncResult).toEqual(asyncResult);
            expect(syncResult).toEqual(bufferResult);
            expect(syncResult).toEqual(bufferAsyncResult);

            expect(syncResult.format).toBe('json');
            expect(syncResult.header.version).toBe(13);
            expect(syncResult.meta?.isFileData).toBe(false);
            expect(syncResult.meta?.appName).toBe('32dbb6444ce14e9198129b746c0d056f');
            expect(syncResult.meta?.buildVersion).toBe('1.4.30.0');
            expect(syncResult.meta?.launchExe).toBe('TheFalconeer.exe');

            const firstFile = syncResult.fileList!.fileManifestList[0];
            expect(firstFile.filename).toBe('MonoBleedingEdge/EmbedRuntime/mono-2.0-bdwgc.dll');
            expect(firstFile.fileSize).toBe(3_919_360);
            expect(syncResult.downloadSize).toBeGreaterThan(0);
            expect(syncResult.installSize).toBeGreaterThan(syncResult.downloadSize);
        });
    });

    describe('Manifest Summary API', () => {
        it('should return consistent lightweight summaries for sync, async, and buffer variants', async () => {
            const full = parseManifestSync(manifestPath);
            const s1 = parseManifestSummarySync(manifestPath);
            const s2 = await parseManifestSummaryAsync(manifestPath);
            const s3 = parseManifestBufferSummary(manifestBuffer);
            const s4 = await parseManifestBufferSummaryAsync(manifestBuffer);

            expect(s1).toEqual(s2);
            expect(s1).toEqual(s3);
            expect(s1).toEqual(s4);

            expect(s1.format).toBe(full.format);
            expect(s1.chunkCount).toBe(full.chunkList!.count);
            expect(s1.fileCount).toBe(full.fileList!.count);
            expect(s1.downloadSize).toBe(full.downloadSize);
            expect(s1.installSize).toBe(full.installSize);
            expect(s1.isCompressed).toBe(true);
            expect(s1.isEncrypted).toBe(false);
            expect(s1.sha1Verified).toBe(true);
        });
    });
});
