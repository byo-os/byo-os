interface GuestPipes {
    files: GuestFiles;
    daemon?: { stdout: AsyncIterable<Uint8Array>; write(bytes: Uint8Array): void };
    launch(target: string): void;
    pixels?: (size: number, x: number, y: number) => Promise<Record<string, string>>;
    live?(element: HTMLElement, source: string): { dispose(): void };
    capture(): void;
    characters: boolean;
    stdout: AsyncIterable<Uint8Array>;
    write(bytes: Uint8Array): void;
}

interface GuestFiles {
    importFile(file: File): Promise<string>;
    importFolder(
        folder: FileSystemDirectoryHandle,
        copied: (path: string, file: File) => void,
    ): Promise<string>;
    list(path: string): Promise<{ name: string; directory: boolean }[]>;
    rename(path: string, oldName: string, newName: string): Promise<void>;
    savePath(name: string): Promise<string>;
}
