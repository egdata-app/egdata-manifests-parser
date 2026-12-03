import { describe, it, expect } from 'vitest';
import { readdirSync } from 'fs';
import { join } from 'path';
import { parseManifestAsync, type Chunk } from '../index.js';

describe('Comprehensive Manifest Testing', () => {
    const testManifestsDir = join(__dirname, '..', 'test-manifests');
    const manifestFiles = readdirSync(testManifestsDir).filter((file) =>
        file.endsWith('.manifest'),
    );

    describe('All Test Manifests', () => {
        it('should have test manifest files available', () => {
            expect(manifestFiles.length).toBeGreaterThan(0);
        });

        manifestFiles.forEach((file) => {
            describe(`Testing: ${file}`, () => {
                const filePath = join(testManifestsDir, file);

                it('should parse successfully with accurate sizes and structure', async () => {
                    const manifest = await parseManifestAsync(filePath);

                    expect(manifest).toBeDefined();
                    expect(manifest.sha1Verified).toBe(true);
                    expect(manifest.header.sha1Hash).toMatch(/^[a-fA-F0-9]{40}$/);

                    if (manifest.meta) {
                        expect(manifest.meta.appName).toBeTypeOf('string');
                        expect(manifest.meta.buildVersion).toBeTypeOf('string');
                    }

                    const chunkElements = manifest.chunkList?.elements ?? [];
                    const downloadSizeBytes = chunkElements.reduce(
                        (sum: number, chunk: Chunk) => sum + chunk.fileSize,
                        0,
                    );
                    const installedSizeBytes = chunkElements.reduce(
                        (sum: number, chunk: Chunk) => sum + chunk.windowSize,
                        0,
                    );

                    expect(manifest.downloadSize).toBe(downloadSizeBytes);
                    expect(downloadSizeBytes).toBeGreaterThan(0);
                    expect(installedSizeBytes).toBeGreaterThan(0);
                    expect(downloadSizeBytes).toBeLessThanOrEqual(installedSizeBytes);
                    expect(manifest.installSize).toBeGreaterThan(0);
                });

                if (file === 'corrupted-large.manifest') {
                    it('should parse all 84 files without 10k chunk limit desync', async () => {
                        const manifest = await parseManifestAsync(filePath);
                        const files = manifest.fileList?.fileManifestList ?? [];
                        expect(files.length).toBe(84);
                        expect(files.every((f) => f.fileSize > 0)).toBe(true);
                        expect(manifest.installSize).toBeGreaterThan(100_000_000_000);
                    });
                }

                if (file === 'truncated-recoverable.manifest') {
                    it('should parse all 90 files without 10k chunk limit desync', async () => {
                        const manifest = await parseManifestAsync(filePath);
                        const files = manifest.fileList?.fileManifestList ?? [];
                        expect(files.length).toBe(90);
                        expect(files.every((f) => f.fileSize > 0)).toBe(true);
                        expect(manifest.installSize).toBeGreaterThan(20_000_000_000);
                    });
                }

                if (file.includes('json')) {
                    it('should handle JSON format manifests', async () => {
                        const manifest = await parseManifestAsync(filePath);
                        expect(manifest.format).toBe('json');
                        expect(manifest.meta?.launchExe).toBeTypeOf('string');
                        expect(manifest.chunkList).toBeDefined();
                        expect(manifest.fileList).toBeDefined();
                    });
                }

                if (file.includes('small')) {
                    it('should handle small manifests efficiently', async () => {
                        const manifest = await parseManifestAsync(filePath);
                        expect(manifest.chunkList?.count).toBeLessThan(1000);
                        expect(manifest.fileList?.count).toBeLessThan(500);
                    });
                }
            });
        });
    });

    describe('Error Handling', () => {
        it('should reject non-existent files', async () => {
            await expect(parseManifestAsync('/non/existent/file.manifest')).rejects.toThrow();
        });

        it('should reject invalid file formats', async () => {
            await expect(parseManifestAsync(__filename)).rejects.toThrow();
        });
    });

    describe('Performance', () => {
        it('should parse all manifests concurrently within reasonable time', async () => {
            const startTime = Date.now();

            await Promise.all(
                manifestFiles.map((file) => parseManifestAsync(join(testManifestsDir, file))),
            );

            const totalTime = Date.now() - startTime;
            console.log(`\nParsed ${manifestFiles.length} manifests in ${totalTime}ms`);
            expect(totalTime).toBeLessThan(10000);
        });
    });
});
