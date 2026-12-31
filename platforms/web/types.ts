// Wire format of byo_runtime::bridge::Bridge. Props are open-ended on the wire.
type Prop = string | true | undefined;
interface Props {
    [name: string]: Prop;
    class?: string; label?: string; title?: string; text?: string; content?: string;
    name?: string; route?: string; value?: string; "default-value"?: string;
    icon?: string; "action-icon"?: string; index?: string; count?: string;
    type?: string; path?: string; paths?: string; url?: string; data?: string;
    filters?: string; filter?: string; format?: string; to?: string; base64?: string;
    html?: string; parts?: string; size?: string; family?: string; color?: string;
    placeholder?: string; unit?: string; detail?: string; state?: string; events?: string;
    transition?: string; action?: string; badge?: string; selected?: string; order?: string;
    note?: string; footer?: string; direction?: string; purpose?: string; check?: string;
    window?: string; toggles?: string; shortcut?: string; tooltip?: string; accept?: string;
    min?: string; max?: string; step?: string; width?: string;
}
type Handle = number | null;
// Mirror byo_runtime::bridge::action. Only mount serializes these tuples.
type ViewSize = [width: number, height: number, contentWidth: number, contentHeight: number];
type MediaReport = [state: string, position: number, duration: number, error: string];
type Control =
    | [code: 0|1|5|9|15]
    | [code: 2|3|4|6|10|13|14, value: string]
    | [code: 7|8, key: [key: string, code: string, modifiers: number]]
    | [code: 11, configure: [width: number, height: number, phone: boolean]]
    | [code: 12, range: [first: number, last: number]]
    | [code: 16, context: [id: string, x: number, y: number]]
    | [code: 17, scroll: [x: number, y: number]]
    | [code: 18, size: ViewSize]
    | [code: 19, answer: [button: string, text: string, checked: boolean]]
    | [code: 20, media: MediaReport]
    | [code: 21, files: [event: "select"|"open"|"navigate", paths: string, name: string]]
    | [code: 22, font: [event: "input"|"change"|"select", family: string, size: number, weight: number, italic: boolean]]
    | [code: 23, loaded: [type: string, width: number, height: number, error: string]]
    | [code: 24, picked: [path: string, type: string, width: number, height: number]]
    | [code: 25, marks: [data: string, undo: boolean, redo: boolean]]
    | [code: 26, pointer: [event:string,x:number,y:number,clientX:number,clientY:number,button:number,mods:number]]
    | [code: 27, input: RichValue]
    | [code: 28, format: RichFormat]
    | [code: 29, selected: [ranges: string, current: number]]
    | [code: 30, sort: [column: string, descending: boolean]]
    | [code: 40, reply: Reply];
type Send = (handle: Handle, ...action: Control) => void;
type Decide = (width: number, dx: number, dy: number) => number;
interface Panes {sidebar: boolean; content: boolean; back: boolean; still?: boolean}
interface PaneLayout {
    split: number; edge: number; duration: number; reverse: boolean;
    sidebar: string; wide: Panes; compact: Panes;
}
type Options = [string,string][];
interface RenderNode {
    id: string; kind: string; parent: string|null; children: string[]; props: Props; handle: Handle;
    navigation?: PaneLayout|null; operation?: string|null; options?: Options|null;
    needsMenu?: boolean; steps?: [number,number];
    alert?: {buttons: Options; primary: string; escape: string};
}
type ServiceRequest = {ticket: number; props: Props} & (
    {kind: "file-dialog"; id: string; target?: never} |
    {kind: string; target: string; id?: never}
);
interface Batch {
    nodes: RenderNode[]; removed: string[]; error?: string;
    focus?: string|null; customize?: string|null; checkpoint?: number|null;
    formats?: FormatMessage[];
    messages?: {id:string; kind:string; props:Props}[];
    listMessages?: {id:string; kind:string; value:string}[];
    services?: ServiceRequest[];
}
interface WebExports {
    memory: WebAssembly.Memory;
    input_buffer(len: number): number;
    icon_candidates(): number;
    icon_types(): number;
    icon_tint(rgb: number): void;
    control(handle: number, code: Control[0]): void;
    back_drag: Decide;
    restore_checkpoint(token: number): number;
    initialize?(): void;
    stdout_chunk?(): void;
    daemon_chunk?(): void;
    import_text?(): void;
    use_settings?(): void;
    main(argc: number, argv: number): number;
}
interface HostElement extends HTMLElement {
    selectRow?: (index: string) => void;
    rich?: RichField;
    body?: HTMLElement; scrollBody?: HTMLElement; scrollObserver?: ResizeObserver;
    preview?: {dispose(): void; path?: string; modified?: Prop; entry?: Grant; update?(props: Props): void};
    popupListeners?: AbortController; lastHTML?: string; localChoice?: string|boolean|number;
    optionSignature?: string; showPage?(): void; reportViewSize?(): void; lastSize?: string;
    heading?: boolean; unavailable?: boolean; itemHidden?: Prop; lastCollapsed?: Prop;
    collapsed?: boolean; lastSelected?: string; columns?: number; layoutColumns?: number;
    tableHeader?: HTMLElement;
    tableColumns?: {name:string; title:string; width:number; right:boolean}[];
    windowClose?: HTMLButtonElement;
    anchor?: number; tabPlace?: number; stepTab?(by: number, to?: string|number): void;
    sidebarChanged?(): void; committed?: string; wanted?: Prop[]; configured?: string[];
    mediaProps?: Props;
    reveal?(value:string): void; requestRows?(): void;
    tabNode?: RenderNode; current?: string; tabButton?: HTMLButtonElement;
    closeButton?: HTMLButtonElement; addButton?: HTMLButtonElement;
    initialized?: boolean; lastGuestValue?: string; lastColor?: string; reportResize?: boolean; reportedSize?: string;
    lastField?: Prop; lastCheck?: Prop; positioned?: boolean; rootPath?: string; directory?: string;
}
function hostChildren(el: Element): HostElement[] {
    return Array.from(el.children).filter((child): child is HostElement => child instanceof HTMLElement);
}
function flag(value: Prop) {
    return value !== undefined && value !== "false" && value !== "0";
}
function yes(value: Prop) {
    return value === true || value === "true" || value === "1";
}

type DirectoryEntry = FileSystemDirectoryHandle | FileSystemFileHandle;
type Download = {name: string; download: true};
type FileChoice = File | DirectoryEntry | Download;
type Grant = {parent?: string; previews?: Set<() => void>} & (
    {mode:"folder"; file:FileSystemDirectoryHandle} |
    {mode:"open"; file:File|FileSystemFileHandle} |
    {mode:"save"; file:FileSystemFileHandle|Download}
);
interface Reply { [key: string]: Prop; paths?: string; error?: string }
type PickerTypes = {description:string; accept:Record<string,string[]>}[];
interface Window {
    showOpenFilePicker?(options: {multiple:boolean; types:PickerTypes; startIn?:FileSystemDirectoryHandle}): Promise<FileSystemFileHandle[]>;
    showSaveFilePicker?(options: {suggestedName:string; types:PickerTypes; startIn?:FileSystemDirectoryHandle}): Promise<FileSystemFileHandle>;
    showDirectoryPicker?(options: {mode:"read"; startIn?:FileSystemDirectoryHandle}): Promise<FileSystemDirectoryHandle>;
}
