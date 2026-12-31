"""Cross-check BYO declarations, app literals, browser traces and reviewed handling."""
import argparse
from collections import Counter, defaultdict
import csv
import json
from pathlib import Path
import re
import sys

from inventory import OBJECT, ROOT, source, files, providers

HERE = Path(__file__).parent
SNAPSHOT = HERE / 'web-trace.json'
REPORT = HERE / 'web-properties.md'
# The class words that make no rule in the browser, as classes.test.cjs has found out
UNKNOWN = HERE / 'web-classes.txt'
WEB = ROOT / 'platforms/web'
# Ordered property tables in the corresponding manuals. Empty entries are
# request/reply schemas rather than object properties.
TABLES = {
    'APPS':['application'], 'FOLDERS':['shared-folder'], 'MESSAGES':['conversation'],
    'TRANSFER':['transfer'], 'VERSIONS':['repository'], 'TOGETHER':['notification','activity'],
    'COMMANDS':['commands'], 'COLOR':['screen display','buffer'], 'CLIPBOARD':['clipboard'],
    'SCALE':['display'], 'TEXT':['text','font'], 'LAYERS':['view layer'], 'RELIEF':['view layer'],
    'ASSISTANT':['',''], 'CAPTURE':[''], 'SPEECH':[''], 'SEARCH':[''], 'WEATHER':[''],
    'DESKTOP': ['notification', 'task', 'menu', '', 'appearance'],
    'BUTTONS': ['button', 'button-group'],
    'TOOLBARS': ['toolbar', 'toolbar-item'],
    'CONTROLS': ['navigation-view'],
    'LISTS': ['list-view grid-view', 'source-item'],
    'ALERTS': ['alert'], 'TABS': ['tab-view', 'tab'],
    'INPUT': ['', 'text-field'], 'WINDOWS': ['app-window', 'document-title', 'window-sample', 'floating-panel'],
    'ICONS': ['icon', ''], 'POPUPS': ['popup'], 'MEDIA': ['media-view'],
    'FILES': ['file-view file-browser', 'file-preview', '', ''],
    'PICKERS': ['color-well color-dialog', 'image-picker', 'annotation-view', 'print-dialog', 'code-scanner'],
    'FONTS': ['', '', 'font-dialog font-well'], 'CHARACTERS': ['character-view', ''],
    'WEBVIEW': ['web-view'], 'SETTINGS': ['setting'], 'SHARE': ['share'],
    'SCREENS': ['screen'], 'BUFFERS': ['buffer', ''], 'SAFE_AREAS': ['view'],
}
# Additional contracts in prose and shared control code, including defaults.
EXTRA = {
    'color-picker color-slider color-wheel color-spectrum color-crayons color-swatches':'value label disabled group class',
    'color-picker':'alpha pages parts', 'color-slider':'channel orientation',
    'color-swatches':'colors palette columns',
    'font-view':'family size weight italic stretch category sizes parts class',
    'command':'label detail icon shortcut keywords checked', 'action':'name label',
    'button':'aria-label solid tone raised selected tooltip name',
    'toolbar-space':'flexible', 'toolbar-separator':'class',
    'text-field':'spans paragraphs events aria-label',
    'list-view':'columns sort descending exact', 'list-item':'index swipe swipe-start editing class',
    'source-list':'class selected count draggable events disabled',
    'checkbox switch':'label checked default-checked disabled class',
    'slider':'from ticks min max step value default-value mark label plain class disabled',
    'scrollbar':'content-size viewport-size scroll-position style direction class disabled',
    'scroll-view':'direction scrollbar scroll-x scroll-y default-scroll-x default-scroll-y content-class class events refreshes refreshing',
    'stepper':'min max step value default-value unit plain size disabled class',
    'progress-bar':'value max label detail state class disabled',
    'share-bar':'options total legend label detail size selectable value class disabled',
    'select radio-group segmented tabs':'options value default-value class disabled size',
    'select':'icons placeholder', 'radio-group':'inline',
    'form-group':'title footer plain class hidden order', 'form-row':'icon label note stacked disabled class movable with hidden',
    'navigation-view':'showing panes private class',
    'file-dialog':'mode accept filters filter multiple folder name title parent modeless',
    'thumbnail':'path modified fill size', 'file-icon':'path type size',
    'menu-item':'label icon type checked disabled shortcut standard alternate',
    'clipboard':'text types seat version', 'alert':'field placeholder required check buttons danger default cancel',
    'view':'events autofocus focusable aria-label cursor pointer-events',
}
KEY = r'[a-zA-Z][\w-]*'
EMIT = re.compile(r'\b(?:val|flag|Prop::remove|flag_if|prop_if|with_prop|Prop::new)\(\s*(?:&?(?:mut\s+)?\w+\s*,\s*)?"('+KEY+r')"')
READ = re.compile(r'(?:\b(?:prop|get|flag|has|number|text|is_set)\(\s*&?(?:self\.)?(?:props|properties|p)\s*,|\b(?:self\.)?props\s*\.\s*(?:get|contains_key)\(|\bself\.(?:has_flag|prop|length|number|is)\()\s*"('+KEY+r')"')
# Restrict this heuristic to string literals that resemble layout/style tokens.
UTILITY = re.compile(r'^(?:(?:@?[2-9]?(?:xs|sm|md|lg|xl)|@|phone|desktop|dark|light|hover|focus|active|contrast-more):)*-?(?:(?:w|h|min-w|min-h|max-w|max-h|gap|space|p[xytrbl]?|m[xytrbl]?|flex|grow|shrink|basis|justify|self|items|content|overflow|inset|top|bottom|left|right|rounded|border|text|font|leading|tracking|whitespace|break|opacity|bg|shadow|outline|ring|scale|rotate|translate|transition|duration|ease|skin|inside|pointer-events|backdrop|from|via|to|edge|relief|film|mirror|bubble|z|order)-[\w./%#@\[\]-]+|flex|inline-flex|absolute|relative|hidden|truncate|rounded|border|italic|underline|shadow|grow|shrink|bubble|@container)$')
STRING = re.compile(r'"((?:[^"\\]|\\.)*)"')
NUMERIC = re.compile(r'(?:gap|p|px|py|pt|pb|pl|pr|w|h|max-w|text|rounded)-(?:\[(?:\d+(?:\.\d+)?)px\]|\d+(?:\.\d+)?)')


def snapshot(path):
    raw = json.loads(path.read_text())
    expected = {p.parent.name for p in ROOT.glob('apps/*/Cargo.toml')}
    # Screenshot uses the host's surface picker without emitting a UI tree.
    if set(raw) | {'screenshot'} != expected:
        raise SystemExit(f'Incomplete trace: {sorted(expected ^ set(raw))}')
    result = {}
    for app, rows in sorted(raw.items()):
        groups = defaultdict(list)
        for key, state in sorted(rows.items()):
            if key.startswith('class:'):
                groups['classes'].append(key[6:])
            else:
                groups[state].append(key)
        result[app] = {k: ' '.join(v) for k,v in sorted(groups.items())}
    return json.dumps(result, indent=2, ensure_ascii=False) + '\n'


def compositor():
    fields = {}
    for path in sorted((ROOT/'system/compositor/src/props').glob('*.rs')):
        active = skip = False
        for line, row in enumerate(path.read_text().splitlines(), 1):
            if re.match(r'pub struct \w+Props \{',row):
                active = True
            elif row.startswith('}'):
                active = False
            elif active and '#[prop(skip)]' in row:
                skip = True
            elif active and (field := re.match(r'\s+pub (\w+):',row)):
                if not skip:
                    fields[path.stem,field[1].replace('_','-')] = f'{path.relative_to(ROOT)}#L{line}'
                skip = False
    for (kind,key), ref in list(fields.items()):
        if kind == 'view':
            fields.setdefault(('layer',key),ref)
    return fields


def manuals():
    fields = {}
    for path in sorted([*ROOT.glob('services/**/*.md'),*ROOT.glob('system/compositor/*.md'), ROOT/'apps/commands/COMMANDS.md']):
        if path.stem not in TABLES:
            if re.search(r'^\| Prop',path.read_text(),re.M):
                raise ValueError(f'Unclassified property table in {path}')
            continue
        if len(re.findall(r'^\| Prop',path.read_text(),re.M)) != len(TABLES[path.stem]):
            raise ValueError(f'Check the property table order in {path}')
        tables = iter(TABLES[path.stem])
        group = ''
        for line, row in enumerate(path.read_text().splitlines(), 1):
            if row.startswith('| Prop'):
                group = next(tables)
            elif not row.startswith('|'):
                group = ''
            elif group:
                cells = row.split('|')
                kinds = group
                if group in ('font-dialog font-well', 'color-well color-dialog'):
                    for kind in group.split():
                        if f'of a `{kind}`' in cells[2] or f'for a `{kind}`' in cells[2]:
                            kinds = kind
                if path.stem == 'BUTTONS' and cells[2].strip() == 'button':
                    kinds = 'button'
                if path.stem == 'LISTS' and group.startswith('list-view') and cells[2].strip() != 'both':
                    kinds = cells[2].strip(' `')
                if group == 'toolbar-item' and cells[2].strip() == 'all':
                    kinds += ' toolbar-space toolbar-separator button button-group'
                for name in re.findall(r'`([a-z][\w-]*)(?:=[^`]*)?`',cells[1].split(' or ')[0]):
                    for kind in kinds.split():
                        fields[kind,name] = f'{path.relative_to(ROOT)}#L{line}'
    return fields


# Bind only literal property arrays. A variable, helper or closure can
# supply arbitrary additional props, so index all names separately as well.
INLINE = re.compile(r'\s*(?:"(?:[^"\\]|\\.)*"|[\w.]+)\s*,\s*&?\s*\[')
BRACKETS = re.compile(STRING.pattern + r'|[\[\]]')


def inline_pairs(text):
    for obj in OBJECT.finditer(text):
        args = INLINE.match(text,obj.end())
        if not args:
            continue
        depth = 1
        for token in BRACKETS.finditer(text,args.end()):
            depth += (token[0]=='[') - (token[0]==']')
            if not depth:
                for key in EMIT.finditer(text,args.end(),token.start()):
                    yield (obj[1],key[1]),key.start()
                break


def locations():
    props, classes, readers = (defaultdict(dict) for _ in range(3))
    pairs = {}
    roots = {p.parent.name:p.parent/'src' for p in sorted(ROOT.glob('apps/*/Cargo.toml'))}
    roots['kit'] = ROOT/'libs/kit/src'
    for app, root in roots.items():
        for path in files(root):
            text = source(path)
            def ref(offset):
                return f'{path.relative_to(ROOT)}#L{text.count(chr(10),0,offset)+1}'
            for pair,offset in inline_pairs(text):
                pairs.setdefault(pair,ref(offset))
            for match in EMIT.finditer(text):
                props[match[1]].setdefault(app,ref(match.start()))
            for m in STRING.finditer(text):
                words = m[1].split()
                if not words or len(words)>150:
                    continue
                if len(words)==1 and not re.search(r'(?:class|style|skin|view|text|row|column|format!)',text[max(0,m.start()-65):m.start()]):
                    continue
                for token in words:
                    if UTILITY.fullmatch(token):
                        classes[token].setdefault(app,ref(m.start()))
    for service in sorted(set(providers().values()) | {'menus','popups','apps','messages','transfer','folders','versions','together'}):
        for path in files(ROOT/'services'/service/'src'):
            text = source(path)
            for macro in re.finditer(r'byo_read_props!\((.*?)\);',text,re.S):
                for match in re.compile(r'=\s*"('+KEY+r')"').finditer(text,macro.start(),macro.end()):
                    readers[service,match[1]].setdefault(path.stem,f'{path.relative_to(ROOT)}#L{text.count(chr(10),0,match.start())+1}')
            for match in READ.finditer(text):
                readers[service,match[1]].setdefault(path.stem,f'{path.relative_to(ROOT)}#L{text.count(chr(10),0,match.start())+1}')
    return props, classes, readers, pairs

# Source review. An explicit entry means there is a path for this kind.
# Prefix ~ for a weaker interpretation. Do not infer support from a read.
HANDLERS = """
view aria-label focusable ~events tooltip
view layer: ~transition ~background-image ~enter
window ~title ~transition
text layer window: ~events
text-field tabs submit
app-window ~title ~width ~height ~parent ~sheet ~modal ~fixed
window-sample title width height active left top
document-title title edited note ~path
button aria-label ~sign ~opens-menu ~solid disabled label selected ~variant ~size ~name ~icon ~raised ~tone ~pressed ~toggles ~tooltip ~primary
button-group ~disabled ~size separators
checkbox switch: label checked default-checked disabled
radio-group inline
radio-group segmented tabs select: aria-label label value default-value disabled ~options
select placeholder ~variant
stepper label value default-value min max step unit plain disabled
slider min max step value default-value disabled ~events
progress-bar label detail value max ~state
share-bar label detail legend selectable value ~options ~total
alert title text check checked field placeholder required buttons cancel default danger ~purpose
scroll-view direction scroll-x scroll-y default-scroll-x default-scroll-y ~scrollbar ~events
list-view grid-view source-list: count selected disabled ~selection ~tap
list-view grid-view: item-height
list-view ~columns sort descending
grid-view item-width
list-item index
source-item label index heading collapsible collapsed badge count level disabled detail action ~icon ~action-icon
form-group title note footer plain disabled
form-row label note disabled ~stacked
tab-view active order new orientation ~bar
tab label fixed pinned edited ~icon
navigation-view showing first panes can-go-back ~route ~private ~name
toolbar-space flexible
toolbar-item flexible ~min-width
menu label ~window
menu-item label disabled checked ~type ~shortcut ~icon
popup ~at ~x ~y
text-field value default-value multiline read-only disabled ~placeholder ~purpose ~rich ~spans ~paragraphs ~variant ~events
icon size ~name ~accent ~icon-theme ~symbol-theme
file-icon size ~type ~path
file-browser file-view: multiple only-folders show-hidden ~descending ~filter ~view ~path
file-dialog multiple ~mode ~filter ~filters ~name ~title ~parent ~folder ~accept ~modeless
file-preview ~events ~path ~modified ~turn
thumbnail size fill ~path ~modified
media-view controls loop muted ~path ~events ~capture ~volume ~speed ~position ~playing ~autoplay
image-picker accept title ~path ~width ~height ~ratio ~shape ~format ~cut-out
annotation-view read-only ~tool ~tools ~color ~width ~path ~modified ~data
print-dialog title ~path ~paths
web-view ~html ~url
font-dialog title modal italic ~family ~size ~weight ~parts ~category
font ~path
color-dialog color-well: value alpha
color-well disabled label
color-dialog title ~modal
clipboard ~text
share ~text ~title ~url
character-view ~category ~text ~size ~picks ~can-share
"""
# Checked in platforms/web/layout.test.cjs. Partial marks effects for which
# browser compositing or the portable grammar differs from the desktop.
NAVIGATION = """
navigation-view sidebar-width min-sidebar-width max-sidebar-width side resizable collapsed ~collapsible ~content-width ~app-id
"""
# Checked in platforms/web/compact.test.cjs
COMPACT = """
navigation-view title sidebar-title toolbar inside tabs ~compact
"""

TOOLBARS = """
toolbar name ~window ~place ~solid
toolbar-item ~sample ~icon ~field
toolbar-item button-group toolbar-space toolbar-separator: label name
toolbar-item button-group button toolbar-space toolbar-separator: always hidden
toolbar-item button-group button: priority
"""

TYPOGRAPHY = """
text content font-size ~font-family ~color font-weight font-style font-stretch font-variation-settings lang line-height line-through underline text-align ~text-shadow ~white-space ~marks ~spans pointer-events
text-field aria-label capitals enter ~font-family ~grow lang menu rows ~spelling ~text-class wrap
"""
SAFE = """
app-window ~min-width ~min-height ~max-width ~max-height ~fit-height ~decorations ~bar-height
view layer: safe-area safe-corners ~device
"""
LAYOUT = """
view layer: align-items align-self backdrop-blur backdrop-saturate ~background-color ~background-gradient ~border-color ~border-radius border-width bottom ~box-shadow ~clip-corners column-gap default-scroll-x default-scroll-y display ~drop-shadow flex-basis flex-direction flex-grow flex-shrink flex-wrap gap justify-content left margin max-height max-width min-height min-width opacity ~outline overflow overflow-x overflow-y padding position right row-gap scroll-x scroll-y top ~touch-action ~cursor
view layer window: width height ~order pointer-events rotate scale scale-x scale-y translate-x translate-y
layer window: ~rotate-x ~rotate-y ~rotate-z ~scale-z ~translate-z
layer ~transform-style
"""
HOST = set('application command action remote-control state timer display shared-folder conversation transfer repository activity app appearance buffer commands desktop-picture media-player notification reserve screen search-source setting shortcut system-menu task tray-entry'.split())
COMMON = set('class width height left top pointer-events autofocus'.split())
# Qualify implementations that run outside dom.ts.
SOURCE = {
    'navigation-view':'libs/runtime/src/navigation.rs', 'character-view':'services/characters/src/view.rs',
    'icon':'platforms/web/icons.ts', 'text-field':'platforms/web/wasix/rich.ts',
    'font-dialog':'platforms/web/panels.ts', 'web-view':'platforms/web/panels.ts',
    'window-sample':'platforms/web/panels.ts',
    **dict.fromkeys('file-view file-browser file-dialog thumbnail file-preview media-view font'.split(),'platforms/web/services.ts'),
    **dict.fromkeys('annotation-view print-dialog image-picker'.split(),'platforms/web/pictures.ts'),
}


def rules(handlers=HANDLERS):
    result = {}
    for row in handlers.strip().splitlines():
        names, _, keys = row.partition(':')
        if not keys:
            names,keys = row.split(' ',1)
        for kind in names.split():
            for item in keys.split():
                result[kind,item.lstrip('~')] = 'Partial' if item.startswith('~') else 'Mapped'
    return result


def traces():
    apps = json.loads(SNAPSHOT.read_text())
    observed = defaultdict(dict)
    utilities = defaultdict(set)
    for app, groups in apps.items():
        for state, entries in groups.items():
            for entry in entries.split():
                if state == 'classes':
                    utilities[entry].add(app)
                else:
                    kind, key = entry.rsplit('.',1)
                    observed[kind,key][app] = state
    return observed, utilities


def property_rows(observed, emitted=None):
    layout = rules(LAYOUT)
    safe = rules(SAFE)
    typography = rules(TYPOGRAPHY)
    bars = rules(TOOLBARS)
    panes = rules(NAVIGATION)
    compact = rules(COMPACT)
    review = rules() | layout | safe | typography | bars | panes | compact
    specs = manuals()
    specs.update(compositor())
    for kinds, keys in EXTRA.items():
        for kind in kinds.split():
            for key in keys.split():
                specs.setdefault((kind,key),'supplement')
    for pair,ref in (emitted or {}).items():
        specs.setdefault(pair,ref)
    for pair in sorted(specs.keys() | observed.keys() | review.keys()):
        kind, key = pair
        visits = observed.get(pair,{})
        status = review.get(pair)
        if not status:
            if pair in {('tab-view','variant'),('share-bar','size'),
                        ('window-sample','decorations')}:
                # Generic layout reads do not implement these widget-specific behaviors.
                status = 'Gap'
            elif kind in HOST:
                status = 'Service'
            elif key == 'hidden':
                status = 'Mapped'
            elif key in COMMON:
                status = 'Partial'
            else:
                status = 'Review' if 'read' in visits.values() else 'Gap'
        via = ''
        if status in ('Mapped','Partial'):
            via = 'platforms/web/dom.ts' if key in COMMON else SOURCE.get(kind,'platforms/web/dom.ts')
            if kind=='text-field' and key not in ('rich','spans','paragraphs'):
                via = 'platforms/web/dom.ts'
            if pair in layout and not key.startswith(('scroll-', 'default-scroll-')):
                via = 'platforms/web/layout.ts'
            if pair in typography:
                via = 'platforms/web/text.ts'
            if pair in panes:
                via = 'platforms/web/navigation.ts'
            if pair in compact:
                via = 'platforms/web/compact.ts'
            if pair in bars:
                via = 'platforms/web/toolbars.ts'
            if pair in safe:
                via = 'platforms/web/safe.ts'
        yield (kind,key,status,specs.get(pair,''),via,visits)


def css_handlers():
    selectors = {}
    for path in [WEB/'dom.css',WEB/'controls.css']:
        for line,row in enumerate(path.read_text().splitlines(),1):
            for match in re.finditer(r'\.((?:[A-Za-z_-]|\\.)[\w-]*(?:\\.[\w-]*)*)',row.split('{')[0]):
                token = match[1]
                selectors.setdefault(token.replace('\\',''),f'{path.relative_to(ROOT)}#L{line}')
    return selectors


def desktop_classes():
    style = ROOT/'system/compositor/src/style'
    for filename, pattern, prefix in [
        ('skins.rs', r'^\s*\(\s*"([a-z][\w-]*)",\s*"', 'skin-'),
        ('tailwind.rs', r'^\s*"([a-z][\w-]*)"\s*=>', ''),
        ('tailwind.rs', r'class\.strip_prefix\("([\w-]+-)"\)', ''),
    ]:
        path = style/filename
        text = source(path)
        for match in re.finditer(pattern,text,re.M):
            token = prefix+match[1]
            if token.endswith('-'):
                token += '*'
            yield token,f'{path.relative_to(ROOT)}#L{text.count(chr(10),0,match.start(1))+1}'


SAFE_CLASS = re.compile(
    r'(?:(?:phone|desktop):)?(?:[pm][xytrbl]?|inset(?:-[xy])?|top|right|bottom|left|h|min-h|max-h)'
    r'-safe(?:-(?:top|bottom))?(?:-(?:offset|or)-(?:toolbar(?:-sm|-md)?|px|[0-9.]+|\[[0-9.]+px\]))?'
)


def class_rows(candidates, utilities):
    css = css_handlers()
    desktop = dict(desktop_classes())
    unknown = set(UNKNOWN.read_text().split()) if UNKNOWN.exists() else set()
    for token in sorted(utilities.keys() | candidates.keys() | desktop.keys()):
        via = css.get(token,'')
        if re.fullmatch(r'rounded-(?:(?:tl|tr|br|bl|l|b|r|t)-)?concentric(?:-[a-z0-9-]+)?',token):
            via = 'platforms/web/layout.ts'
        elif SAFE_CLASS.fullmatch(token):
            via = 'platforms/web/safe.ts'
        elif not token.endswith('*') and token not in unknown:
            via = 'platforms/web/classes.ts'
        elif token == 'hidden':
            via = 'platforms/web/dom.css'
        refs = dict(candidates.get(token,{}))
        if token in desktop:
            refs['compositor'] = desktop[token]
        yield (token,via,utilities.get(token,set()),refs)


def chain(keys):
    return ' '.join(f'`{k}`' for k in sorted(keys)) or '—'


def report(rows, tokens, props, readers):
    bykind = defaultdict(lambda:defaultdict(list))
    observed = Counter()
    traces_count = Counter()
    for kind,key,status,_,_,visits in rows:
        bykind[kind][status].append(key)
        if visits:
            observed[kind,key] = len(visits)
            traces_count[status] += 1
    counts = Counter(row[2] for row in rows)
    calls = [t for t in tokens if t[2]]
    unsupported = [t for t in calls if not t[1]]
    out = ['# Web property audit','',
           'See the [findings and reproduction steps](web-audit.md) before interpreting the counts. '
           'This is a source and trace inventory. No row certifies full behavior.','',
           f'**{len(rows)} object/property pairs** across {len(bykind)} kinds. '
           f'{len(observed)} pairs appeared in the recorded browser run.','',
           '| Finding | Inventory | Observed pairs |','| --- | ---: | ---: |']
    statuses = ['Mapped','Partial','Gap','Review','Service']
    for status in statuses:
        out.append(f'| {status} | {counts[status]} | {traces_count[status]} |')
    out += ['', '## Gaps seen in the most apps','',
            'Counts use distinct pages in the trace. A shared component can account for many pages.',
            '', '| Property | Apps | Example pages |','| --- | ---: | --- |']
    for kind,key,status,_,_,visits in sorted(rows,key=lambda row:-len(row[-1])):
        if status in ('Gap','Review') and len(visits)>=3:
            out.append(f'| `{kind}.{key}` | {len(visits)} | {", ".join(sorted(visits)[:4])} |')
    out += ['', '## Properties by kind','',
            'Mapped means a specific code path exists. Partial means limited semantics or styling. '
            'Gap means no applicable consumer was identified. Review means a read was observed but its effect needs checking. '
            'Service entries are outside the DOM adapter and need a separate provider assessment.',
            '', '| Kind | Mapped | Partial | Gap | Review | Service |','| --- | --- | --- | --- | --- | --- |']
    for kind in sorted(bykind.keys() | providers().keys()):
        out.append(f'| `{kind}` | ' + ' | '.join(chain(bykind[kind][s]) for s in statuses)+' |')
    out += ['', '## Class tokens','',
            f'Of {len(calls)} observed tokens, {len(unsupported)} have no direct CSS selector or utility handler match. '
            'Matching a selector does not establish that it wins the cascade or applies in this context. '
            'A token can also describe a default style, or need a desktop theme.','',
            '| Missing direct match | Apps |','| --- | ---: |']
    common = defaultdict(list)
    for token,_,apps,_ in unsupported:
        common[len(apps)].append(token)
    for n, names in sorted(common.items(),reverse=True):
        out.append(f'| {chain(names)} | {n} |')
    out += ['', '### Observed with a browser rule', '', chain(t[0] for t in calls if t[1]),'',
            '### Additional class candidates from app, kit and compositor source','',
            'String matches include inactive paths, default skins and possible identifiers. A trailing * marks a desktop prefix family. Only concrete tokens are tested against numeric utilities.','',
            '**No rule found**','',chain(t[0] for t in tokens if not t[1] and not t[2]),'',
            '**Rule found**','',chain(t[0] for t in tokens if t[1] and not t[2]),'',
            '## Unbound property names','',
            'This second pass catches literals outside the typed inventory. These can be request, event or saved-state '
            'keys as well as properties. Identical spellings across kinds are not interchangeable. '
            'Use the CSV for the full index including overlapping names.','']
    bound = {k for _,k,*_ in rows}
    out += [f'App and kit emission candidates ({len(props)} names in total) without a matching property name','',chain(props.keys()-bound),'',
            '### Desktop reader candidates by service','',
            'A service may handle multiple kinds and messages. Entries below are absent from the corresponding '
            'provider’s typed rows. A match here is a lead, not proof of an ignored control property.','']
    owners = providers() | {'application':'apps','conversation':'messages','transfer':'transfer',
                            'shared-folder':'folders','repository':'versions','activity':'together','app-window':'windows','menu':'menus','menu-item':'menus','popup':'popups'}
    pairs = {(owners.get(k),p) for k,p,*_ in rows}
    for service in sorted({s for s,_ in readers}):
        out.append(f'- **{service}** '+chain(k for s,k in readers if s==service and (s,k) not in pairs))
    return '\n'.join(out)+'\n'


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--trace',type=Path,help='Refresh the observation snapshot from a full --all run')
    parser.add_argument('--csv',type=Path)
    parser.add_argument('--tokens',action='store_true',help='Print the class words to try out in the browser')
    parser.add_argument('--check',action='store_true')
    parser.add_argument('--write',action='store_true')
    args=parser.parse_args()
    if args.tokens:
        words = {row[0] for row in class_rows(locations()[1],traces()[1])}
        print('\n'.join(sorted(w for w in words if not w.endswith('*') and not SAFE_CLASS.fullmatch(w))))
        return
    if args.trace:
        SNAPSHOT.write_text(snapshot(args.trace))
    observed, utilities = traces()
    props, classes, readers, emitted = locations()
    rows = list(property_rows(observed,emitted))
    tokens = list(class_rows(classes,utilities))
    result = report(rows,tokens,props,readers)
    if args.csv:
        with args.csv.open('w',newline='') as file:
            w = csv.writer(file)
            w.writerow(['Scope','Kind','Name','Finding','Declaration or first source','Browser source','Observed pages','DOM read pages'])
            for kind,key,status,ref,via,visits in rows:
                w.writerow(['property',kind,key,status,ref,via,' '.join(sorted(visits)),
                            ' '.join(sorted(app for app,v in visits.items() if v=='read'))])
            for token,via,apps,candidates in tokens:
                w.writerow(['class','',token,'Rule' if via else 'No direct rule',next(iter(candidates.values()),''),via,' '.join(sorted(apps)),''])
            for key,refs in sorted(props.items()):
                for app,ref in refs.items():
                    w.writerow(['emitter',app,key,'Candidate',ref,'','',''])
            for (service,key),refs in sorted(readers.items()):
                w.writerow(['reader',service,key,'Candidate',next(iter(refs.values())),'','',''])
    if args.write:
        REPORT.write_text(result)
    elif args.check:
        if REPORT.read_text()!=result:
            sys.exit('Stale web-properties.md. Review changes and run --write.')
    elif not args.csv:
        print(result,end='')


if __name__ == '__main__':
    main()
