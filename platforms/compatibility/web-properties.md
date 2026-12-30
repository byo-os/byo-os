# Web property audit

See the [findings and reproduction steps](web-audit.md) before interpreting the counts. This is a source and trace inventory. No row certifies full behavior.

**1254 object/property pairs** across 97 kinds. 369 pairs appeared in the recorded browser run.

| Finding | Inventory | Observed pairs |
| --- | ---: | ---: |
| Mapped | 177 | 87 |
| Partial | 230 | 111 |
| Gap | 573 | 134 |
| Review | 0 | 0 |
| Service | 274 | 37 |

## Gaps seen in the most apps

Counts use distinct pages in the trace. A shared component can account for many pages.

| Property | Apps | Example pages |
| --- | ---: | --- |
| `app-window.app-id` | 51 | about, agenda, agents, backup |
| `app-window.min-height` | 49 | agenda, agents, backup, character-map |
| `app-window.min-width` | 49 | agenda, agents, backup, character-map |
| `app-window.decorations` | 46 | agenda, agents, backup, calculator |
| `app-window.bar-height` | 45 | agenda, agents, backup, calculator |
| `toolbar.name` | 44 | agenda, agents, backup, calculator |
| `toolbar.window` | 44 | agenda, agents, backup, calculator |
| `menu-item.standard` | 43 | agenda, agents, backup, calculator |
| `toolbar-item.label` | 34 | agenda, agents, calculator, character-map |
| `navigation-view.collapsible` | 33 | agenda, agents, backup, character-map |
| `toolbar-item.always` | 32 | agenda, agents, calculator, character-map |
| `button.always` | 31 | agenda, agents, backup, character-map |
| `text-field.spelling` | 28 | agenda, agents, character-map, chat |
| `navigation-view.app-id` | 22 | agenda, agents, character-map, chat |
| `view.safe-area` | 19 | backup, contacts, devices, disk-usage |
| `view.safe-corners` | 18 | backup, contacts, devices, disk-usage |
| `app-window.path` | 17 | agents, config-editor, disk-usage, disk-utility |
| `navigation-view.title` | 16 | backup, contacts, containers, devices |
| `navigation-view.sidebar-title` | 15 | backup, contacts, containers, devices |
| `navigation-view.toolbar` | 15 | backup, contacts, devices, forecast |
| `button-group.label` | 14 | agenda, config-editor, disk-usage, font-book |
| `toolbar-item.field` | 11 | agenda, character-map, config-editor, contacts |
| `toolbar-item.name` | 10 | calculator, config-editor, contacts, device-info |
| `file-dialog.parent` | 9 | contacts, disk-usage, disk-utility, editor |
| `app-window.menus` | 7 | calculator, minefield, paint, preferences |
| `view.order` | 7 | commands, desktop, device-info, launcher |
| `button-group.name` | 6 | disk-usage, lexicon, mail, paint |
| `document-title.window` | 6 | disk-usage, font-book, notes, paint |
| `toolbar-item.priority` | 6 | agenda, containers, help, rules |
| `file-dialog.accept` | 5 | disk-usage, feedback, paint, photos |
| `list-view.sections` | 5 | contacts, font-book, keyring, launcher |
| `select.events` | 5 | agenda, contacts, feedback, preferences |
| `view.translate-y` | 5 | launcher, maps, panel, reader |
| `app-window.zoom` | 4 | machines, maps, player, terminal |
| `list-view.draggable` | 4 | contacts, mail, notes, reminders |
| `list-view.swipe` | 4 | mail, notes, reader, reminders |
| `navigation-view.compact` | 4 | containers, photos, podcasts, reminders |
| `navigation-view.resizable` | 4 | font-book, icon-browser, licenses, reminders |
| `text-field.rows` | 4 | agenda, config-editor, contacts, feedback |
| `text-field.text-class` | 4 | editor, feedback, licenses, translate |
| `toolbar-item.sample` | 4 | character-map, lexicon, minefield, viewer |
| `view.focus-over` | 4 | commands, editor, launcher, notes |
| `view.touch-action` | 4 | paint, reader, solitaire, terminal |
| `app-window.keep-size` | 3 | color-meter, solitaire, terminal |
| `navigation-view.inside` | 3 | contacts, mail, notes |
| `navigation-view.min-sidebar-width` | 3 | contacts, mail, notes |
| `tab-view.detachable` | 3 | editor, explorer, terminal |
| `tab-view.overview` | 3 | editor, explorer, terminal |
| `tab-view.variant` | 3 | editor, explorer, terminal |
| `tab-view.window` | 3 | editor, explorer, terminal |
| `text-field.aria-label` | 3 | feedback, reader, translate |
| `text-field.grow` | 3 | agenda, config-editor, contacts |
| `view.border-color` | 3 | agenda, preferences, reminders |
| `view.clip-corners` | 3 | agenda, maps, viewer |
| `view.translate-x` | 3 | launcher, maps, solitaire |

## Properties by kind

Mapped means a specific code path exists. Partial means limited semantics or styling. Gap means no applicable consumer was identified. Review means a read was observed but its effect needs checking. Service entries are outside the DOM adapter and need a separate provider assessment.

| Kind | Mapped | Partial | Gap | Review | Service |
| --- | --- | --- | --- | --- | --- |
| `action` | — | — | — | — | `label` `name` |
| `activity` | — | — | — | — | `document` `state` `title` `type` `url` `window` |
| `alert` | `buttons` `cancel` `check` `checked` `danger` `default` `field` `placeholder` `required` `text` `title` | `purpose` | `app-id` `icon` `only-people` `parent` `seat` | — | — |
| `annotation-view` | `read-only` | `color` `data` `modified` `path` `tool` `tools` `width` | `detail` `fill` `page` `type` | — | — |
| `app` | — | — | — | — | `app-id` |
| `app-window` | — | `class` `fixed` `height` `modal` `parent` `sheet` `title` `width` | `app-id` `attention` `bar-height` `buttons` `closable` `controls` `decorations` `detents` `fit-height` `from` `heading` `icon` `keep-size` `max-height` `max-width` `menus` `min-height` `min-width` `orientation` `path` `picture` `shape` `status-bar` `tool` `unlisted` `x` `y` `zoom` | — | — |
| `appearance` | — | — | — | — | `accent` `app-accents` `app-icon-background` `app-icon-shading` `app-icon-shape` `buttons-padding` `color-scheme` `contrast` `control` `desktop-look` `desktop-picture` `dialog-padding` `dock-gap` `dock-look` `dock-margin` `dock-side` `dock-tile` `file-icon-size` `group-look` `icon-colors` `icon-theme` `item-size` `launcher-look` `list-padding` `menu-bar` `menu-bar-height` `menu-bar-style` `menu-look` `menu-signs` `navigation-look` `overscroll` `panel-logo` `panel-look` `pixel-fonts` `pointer-color` `pointer-shake` `pointer-size` `pointer-theme` `progress-block` `reduced-motion` `scroll-arrows` `scroll-bar-side` `scroll-bars` `search-sign` `select-look` `sheet-look` `start-look` `stepper-look` `switch-look` `symbol-theme` `tab-look` `taskbar-height` `text-scale` `theme` `theme-accent` `titlebar-height` `titlebar-raise` `titlebar-shape` `titlebars` `tool-icon-size` `tool-size` `toolbar-look` `toolbar-md-size` `toolbar-size` `toolbar-sm-size` `window-box-width` `window-button-gap` `window-button-height` `window-button-width` `window-buttons` `window-close-width` `window-frame-bottom` `window-frame-corners` `window-frame-top` `window-frame-width` `window-signs` `window-title` |
| `application` | — | — | — | — | `accent` `app-id` `badge` `categories` `comment` `console` `continues` `generic-name` `hidden` `icon` `keywords` `name` `native` `running` `shares` `starting` `types` `web` `windows` |
| `buffer` | — | — | — | — | `color` `color-matrix` `color-range` `damage` `format` `frame` `height` `max-luminance` `modifier` `offset` `path` `shm` `stride` `white-luminance` `width` |
| `button` | `disabled` `hidden` `label` `selected` | `class` `icon` `name` `pressed` `primary` `raised` `size` `toggles` `tone` `tooltip` `variant` | `always` `aria-label` `opens-menu` `priority` `sign` `solid` | — | — |
| `button-group` | `hidden` `separators` | `class` | `always` `disabled` `label` `name` `priority` `size` | — | — |
| `character-view` | — | `autofocus` `can-share` `category` `class` `height` `picks` `size` `text` `width` | — | — | — |
| `checkbox` | `checked` `default-checked` `disabled` `label` | `class` | — | — | — |
| `clipboard` | — | `text` | `data` `path` `seat` `types` `version` | — | — |
| `code-scanner` | — | `class` | `kinds` `label` | — | — |
| `color-crayons` | — | `class` | `disabled` `group` `label` `value` | — | — |
| `color-dialog` | `alpha` `title` `value` | `modal` | `group` `parent` | — | — |
| `color-picker` | — | `class` | `alpha` `disabled` `group` `label` `pages` `parts` `value` | — | — |
| `color-slider` | — | `class` | `channel` `disabled` `group` `label` `orientation` `value` | — | — |
| `color-spectrum` | — | `class` | `disabled` `group` `label` `value` | — | — |
| `color-swatches` | — | `class` | `colors` `columns` `disabled` `group` `label` `palette` `value` | — | — |
| `color-well` | `alpha` `disabled` `label` `value` | `class` | `group` `popover` `size` `tooltip` `variant` | — | — |
| `color-wheel` | — | `class` | `disabled` `group` `label` `value` | — | — |
| `command` | — | — | — | — | `checked` `detail` `icon` `keywords` `label` `shortcut` |
| `commands` | — | — | — | — | `app-id` `asks` `title` `window` |
| `conversation` | — | — | — | — | `closed` `empty` `kind` `last` `last-by` `last-own` `members` `muted` `names` `person` `pinned` `time` `title` `unread` `version` `writing` |
| `desktop-picture` | — | — | — | — | `names` |
| `display` | — | — | — | — | `drawn-scale` `gamut` `hdr` `hdr-capable` `headroom` `height` `limited` `pixel-ratio` `scale` `width` |
| `document-title` | `edited` `note` `title` | `class` `path` | `on-dark` `window` | — | — |
| `file-browser` | `multiple` `only-folders` `show-hidden` | `autofocus` `class` `descending` `filter` `height` `path` `view` `width` | `columns` `desktop` `editable` `icon-size` `info` `menu` `sort` `stacks` `tabs` `toolbar` `widths` `window` `within` | — | — |
| `file-dialog` | `multiple` | `filter` `filters` `mode` `name` `title` | `accept` `folder` `parent` | — | — |
| `file-icon` | `size` | `path` `type` | — | — | — |
| `file-preview` | — | `class` `events` `modified` `path` `turn` | `autoplay` `detail` `inset` `page` | — | — |
| `file-view` | `multiple` `only-folders` `show-hidden` | `autofocus` `class` `descending` `filter` `height` `path` `view` `width` | `columns` `desktop` `editable` `icon-size` `info` `menu` `sort` `stacks` `tabs` `widths` `within` | — | — |
| `floating-panel` | — | `height` `width` | `anchor` `at` `index` `max-height` `parent` `place` `title` `transient` | — | — |
| `font` | — | `path` | `index` | — | — |
| `font-dialog` | `italic` `modal` `title` | `category` `family` `parts` `size` `weight` | `parent` `sizes` `stretch` | — | — |
| `font-view` | — | `class` | `category` `family` `italic` `parts` `size` `sizes` `stretch` `weight` | — | — |
| `font-well` | — | `class` | `category` `disabled` `family` `italic` `label` `parts` `size` `sizes` `stretch` `weight` | — | — |
| `form-group` | `disabled` `footer` `hidden` `note` `plain` `title` | `class` | `order` | — | — |
| `form-row` | `disabled` `hidden` `label` `note` | `class` `stacked` | `icon` `movable` `with` | — | — |
| `grid-view` | `count` `disabled` `item-height` `item-width` `selected` | `autofocus` `class` `height` `selection` `tap` `width` | `draggable` `events` `headings` `letters` `refreshes` `refreshing` `sections` | — | — |
| `icon` | `hidden` `size` | `accent` `class` `icon-theme` `name` `symbol-theme` | `app-icon-shape` | — | — |
| `image-picker` | `accept` `title` | `cut-out` `format` `height` `path` `ratio` `shape` `width` | `folder` `max-size` `parent` | — | — |
| `layer` | `hidden` | `autofocus` `background-color` `background-gradient` `background-image` `class` `enter` `height` `left` `pointer-events` `top` `transition` `width` | `accent` `accent-from` `align-items` `align-self` `all-keys` `alpha-mode` `anisotropy-rotation` `anisotropy-strength` `attenuation-color` `attenuation-distance` `backdrop-blur` `backdrop-saturate` `background-image-color` `background-image-key` `background-image-repeat` `background-image-slice` `background-image-source` `base-color` `bevel` `border-color` `border-radius` `border-width` `bottom` `box-shadow` `bubble` `clearcoat` `clearcoat-perceptual-roughness` `clip-corners` `column-gap` `cull-mode` `cursor` `default-scroll-x` `default-scroll-y` `depth-bias` `device` `diffuse-transmission` `display` `double-sided` `draggable` `drop-shadow` `edges` `emerge` `emerge-flat` `emissive-color` `emissive-exposure-weight` `events` `exit` `film` `flex-basis` `flex-direction` `flex-grow` `flex-shrink` `flex-wrap` `focus-group` `focus-over` `focusable` `fog-enabled` `format` `gap` `glass` `glass-lines` `glass-shadow` `glass-tint` `input-purpose` `ior` `justify-content` `keep-awake` `margin` `matte` `max-height` `max-width` `metallic` `min-height` `min-width` `mirror` `opacity` `order` `order-mode` `order-scale` `outline` `overflow` `overflow-x` `overflow-y` `padding` `perceptual-roughness` `pointer-lock` `position` `reflectance` `refraction` `relief` `right` `ripple` `rotate` `rotate-x` `rotate-y` `rotate-z` `row-gap` `safe-area` `safe-corners` `scale` `scale-x` `scale-y` `scale-z` `scroll-x` `scroll-y` `specular-transmission` `surface` `thickness` `touch-action` `transform-style` `translate-x` `translate-y` `translate-z` `unlit` | — | — |
| `list-item` | `index` | `class` | `editing` `swipe` `swipe-start` | — | — |
| `list-view` | `count` `disabled` `item-height` `selected` | `autofocus` `class` `columns` `descending` `height` `selection` `sort` `tap` `width` | `draggable` `events` `exact` `headings` `letters` `refreshes` `refreshing` `sections` `swipe` `swipe-start` | — | — |
| `media-player` | — | — | — | — | `app` `app-id` `can` `duration` `position` `status` `title` `volume` |
| `media-view` | `controls` `loop` `muted` | `autoplay` `capture` `class` `events` `height` `path` `playing` `position` `speed` `volume` `width` | `buttons` `lazy` `order` `resume` `show-title` `window` | — | — |
| `menu` | `label` | `window` | `app-id` `bar` `desktop` `priority` `standard` | — | — |
| `menu-item` | `checked` `disabled` `label` | `icon` `shortcut` `type` | `alternate` `standard` | — | — |
| `navigation-view` | `can-go-back` `first` `panes` `showing` | `class` `name` `private` `route` `sidebar-width` | `app-id` `collapsed` `collapsible` `compact` `content-width` `inside` `max-sidebar-width` `min-sidebar-width` `resizable` `side` `sidebar-title` `tabs` `title` `toolbar` | — | — |
| `notification` | — | — | — | — | `app` `body` `category` `default` `from-device` `icon` `image` `progress` `quiet` `same` `sensitive` `summary` `timeout` `transient` `urgency` |
| `popup` | — | `x` `y` | `app-items` `at` `bar` `choice` `closes` `from-y` `menu` `min-width` `seat` `stays` `title` `titles` `window` | — | — |
| `print-dialog` | `title` | `path` `paths` | `page` `parent` | — | — |
| `progress-bar` | `detail` `label` `max` `value` | `class` `state` | `disabled` | — | — |
| `radio-group` | `default-value` `disabled` `inline` `label` `value` | `class` `options` | `size` | — | — |
| `remote-control` | — | — | — | — | `device` |
| `repository` | — | — | — | — | `ahead` `behind` `branch` `changes` `kind` `name` `path` `state` `version` |
| `reserve` | — | — | — | — | `bottom` `dock` `top` |
| `screen` | — | — | — | — | `cutout` `device` `gamut` `hdr` `hdr-capable` `headroom` `height` `main` `name` `of` `pixel-ratio` `pixels` `scale` `width` `window` `x` `y` |
| `scroll-view` | `default-scroll-x` `default-scroll-y` `direction` `scroll-x` `scroll-y` | `class` `events` `scrollbar` | `content-class` `covered` `refreshes` `refreshing` | — | — |
| `scrollbar` | — | `class` | `content-size` `direction` `disabled` `scroll-position` `style` `viewport-size` | — | — |
| `search-source` | — | — | — | — | `app-id` `label` `version` |
| `segmented` | `default-value` `disabled` `label` `value` | `class` `options` | `aria-label` `events` `size` | — | — |
| `select` | `default-value` `disabled` `label` `placeholder` `value` | `class` `options` `variant` | `aria-label` `events` `icons` `size` | — | — |
| `setting` | — | — | — | — | `default` `domain` `key` |
| `share` | — | `text` `title` `url` | `anchor` `name` `parent` `paths` `seat` `type` | — | — |
| `share-bar` | `detail` `label` `legend` `selectable` `value` | `class` `options` `total` | `disabled` `size` | — | — |
| `shared-folder` | — | — | — | — | `bytes` `conflicts` `device` `items` `keepable` `kind` `large` `left-out` `may` `name` `path` `paused` `person` `place` `quota` `repositories` `state` `stored` `text` `with` |
| `shortcut` | — | — | — | — | `keys` `while-locked` |
| `slider` | `default-value` `disabled` `max` `min` `step` `value` | `class` `events` | `from` `label` `mark` `plain` `ticks` | — | — |
| `source-item` | `action` `badge` `collapsed` `collapsible` `count` `detail` `disabled` `heading` `index` `label` `level` | `action-icon` `icon` | `editing` `highlighted` | — | — |
| `source-list` | `count` `disabled` `selected` | `class` `selection` `tap` | `aria-label` `draggable` `events` `focusable` | — | — |
| `state` | — | — | — | — | `text` |
| `stepper` | `default-value` `disabled` `label` `max` `min` `plain` `step` `unit` `value` | `class` | `size` | — | — |
| `switch` | `checked` `default-checked` `disabled` `label` | `class` | `events` | — | — |
| `system-menu` | — | — | — | — | `menu` |
| `tab` | `edited` `fixed` `label` `pinned` | `icon` | `image` `loading` `sound` | — | — |
| `tab-view` | `active` `new` `order` `orientation` | `bar` `class` | `detachable` `group` `overview` `pinnable` `shared` `solid` `variant` `window` | — | — |
| `tabs` | `default-value` `disabled` `label` `value` | `class` `options` | `size` | — | — |
| `task` | — | — | — | — | `app-id` `can` `default` `done` `eta` `icon` `progress` `state` `status` `title` `total` `unit` |
| `text` | `content` `font-size` | `class` `font-family` `pointer-events` | `color` `events` `font-stretch` `font-style` `font-variation-settings` `font-weight` `lang` `line-height` `line-through` `marks` `spans` `text-align` `text-shadow` `underline` `white-space` | — | — |
| `text-field` | `default-value` `disabled` `multiline` `read-only` `value` | `autofocus` `class` `events` `paragraphs` `placeholder` `purpose` `rich` `spans` `variant` | `aria-label` `capitals` `enter` `font-family` `grow` `lang` `menu` `rows` `spelling` `submit` `tabs` `text-class` `wrap` | — | — |
| `thumbnail` | `fill` `size` | `modified` `path` | — | — | — |
| `timer` | — | — | — | — | `delay` |
| `toolbar` | — | `class` | `name` `place` `solid` `window` | — | — |
| `toolbar-item` | `flexible` `hidden` | `class` `min-width` | `always` `field` `icon` `label` `name` `priority` `sample` | — | — |
| `toolbar-separator` | `hidden` | `class` | `always` `label` `name` `priority` | — | — |
| `toolbar-space` | `flexible` `hidden` | — | `always` `label` `name` `priority` | — | — |
| `transfer` | — | — | — | — | `device` `digits` `direction` `done` `for` `items` `left-out` `name` `path` `peer` `person` `state` `text` `total` |
| `tray-entry` | — | — | — | — | `icon` `label` `mode` `modes` `name` `order` `usual` |
| `tty` | — | `class` | `box-shadow` `caret` `cols` `font-family` `font-size` `interactive` `rows` `scrollback` `transition` | — | — |
| `view` | `aria-label` `focusable` `hidden` | `autofocus` `background-color` `background-gradient` `background-image` `class` `cursor` `enter` `events` `height` `left` `pointer-events` `top` `transition` `width` | `accent` `accent-from` `align-items` `align-self` `all-keys` `backdrop-blur` `backdrop-saturate` `background-image-color` `background-image-key` `background-image-repeat` `background-image-slice` `background-image-source` `bevel` `border-color` `border-radius` `border-width` `bottom` `box-shadow` `bubble` `clip-corners` `column-gap` `default-scroll-x` `default-scroll-y` `device` `display` `draggable` `drop-shadow` `edges` `emerge` `emerge-flat` `exit` `film` `flex-basis` `flex-direction` `flex-grow` `flex-shrink` `flex-wrap` `focus-group` `focus-over` `gap` `glass` `glass-lines` `glass-shadow` `glass-tint` `input-purpose` `justify-content` `keep-awake` `keep-size` `label` `margin` `matte` `max-height` `max-width` `min-height` `min-width` `mirror` `only-people` `opacity` `order` `outline` `overflow` `overflow-x` `overflow-y` `padding` `pointer-lock` `position` `refraction` `relief` `right` `ripple` `rotate` `row-gap` `safe-area` `safe-corners` `scale` `scale-x` `scale-y` `scroll-x` `scroll-y` `surface` `tooltip` `touch-action` `translate-x` `translate-y` | — | — |
| `web-view` | `hidden` | `class` `height` `html` `url` `width` | `app-id` `app-name` `app-scope` `display` `events` `fullscreen` `order` `own-keys` `page` `private` `remote-content` `scope` `title-bar` `untrusted` `window` | — | — |
| `window` | — | `class` `height` `pointer-events` `width` | `events` `order` `order-mode` `order-scale` `rotate` `rotate-x` `rotate-y` `rotate-z` `scale` `scale-x` `scale-y` `scale-z` `title` `transition` `translate-x` `translate-y` `translate-z` | — | — |
| `window-sample` | `active` `height` `left` `title` `top` `width` | — | `accent` `app-id` `decorations` `menu-bar` `menu-bar-style` `menus` `window-buttons` | — | — |

## Class tokens

Of 523 observed tokens, 251 have no direct CSS selector or numeric utility match. Matching a selector does not establish that it wins the cascade or applies in this context. A token can also describe a default style, or need a desktop theme.

| Missing direct match | Apps |
| --- | ---: |
| `rounded-concentric` `text-fg` | 47 |
| `px-safe-top-or-toolbar` | 44 |
| `h-safe-top-or-toolbar` | 40 |
| `min-w-0` | 32 |
| `border-line-faint` `text-lg` | 31 |
| `pb-safe-offset-6` | 28 |
| `max-w-md` | 26 |
| `self-start` | 21 |
| `border-b` | 20 |
| `max-w-sm` `min-h-full` `text-base` | 19 |
| `desktop:hidden` `rounded-l-concentric` | 17 |
| `-mb-2` `bg-none` `bg-transparent` `border-y-0` `edge-none` `min-h-toolbar` `py-sidebar` `skin-source-list` | 16 |
| `rounded-bl-concentric` | 15 |
| `desktop:pt-safe` | 14 |
| `left-0` | 11 |
| `items-start` | 9 |
| `rounded-b-concentric` | 8 |
| `break-words` `pb-safe-or-4` | 7 |
| `flex` `max-w-3xl` `pb-safe-offset-5` | 6 |
| `max-w-2xl` `pb-safe-or-6` `skin-status-field` | 5 |
| `@container` `bg-surface` `desktop:h-safe-top` `h-px` `mb-3` `rounded-br-concentric` `rounded-card` `skin-list-detail-label` `skin-list-label` | 4 |
| `bg-control` `bg-line-faint` `border-r` `h-safe-top-or-toolbar-sm` `items-baseline` `pb-safe-offset-2` `phone:h-10` `rounded-item` `rounded-md` `skin-document` `text-2xl` `text-fg-faint` | 3 |
| `bg-fg` `bg-sky-500` `flex-none` `hover:bg-hover` `leading-tight` `ml-auto` `mx-auto` `p-dialog` `pb-safe-offset-3` `pb-safe-offset-4` `pb-safe-or-1.5` `phone:h-control` `phone:pb-safe` `phone:w-8` `phone:w-9` `px-side-item` `right-0` `rounded-always` `rounded-sm` `skin-canvas` `skin-dialog` `skin-dock` `skin-dock-item` `skin-list-selected` `skin-menu-bar` `skin-menu-bar-item` `skin-sheet-title` `skin-toolbar-shade` `tabular-nums` | 2 |
| `-left-[4px]` `-ml-px` `-mt-1` `-mx-6` `-mx-[2px]` `@2xl:border-l` `@2xl:border-t-0` `@2xl:flex-row` `@lg:w-48` `@md:flex-row` `@md:h-full` `@md:w-[180px]` `@md:w-px` `backdrop-blur-[8px]` `basis-0` `bg-accent/8` `bg-amber-400` `bg-amber-500` `bg-black` `bg-black/50` `bg-blue-500` `bg-control/25` `bg-control/30` `bg-control/40` `bg-control/50` `bg-emerald-500` `bg-emerald-700` `bg-fg-faint` `bg-fg-muted` `bg-green-400` `bg-highlight` `bg-linear-to-b` `bg-orange-400` `bg-pink-400` `bg-raised/80` `bg-raised/90` `bg-red-400` `bg-sky-400` `bg-teal-400` `bg-violet-500` `bg-white` `bg-zinc-100` `bg-zinc-950` `border-accent` `border-line-strong` `bottom-[0px]` `bottom-[112px]` `bottom-[1px]` `bottom-[62px]` `bottom-[8px]` `bubble` `contrast-more:bg-raised` `dark:bg-emerald-900` `dark:bg-raised/97` `dark:bg-zinc-700` `dark:bubble-200` `dark:bubble-250` `dark:film-40` `dark:from-zinc-600` `dark:mirror-200` `dark:to-zinc-800` `duration-200` `duration-500` `ease-out` `film-60` `film-80` `from-white` `gap-group` `gap-px` `gap-x-4` `gap-y-3` `h-[150%]` `h-[45%]` `h-item` `h-safe-top` `h-safe-top-or-3` `h-safe-top-or-toolbar-md` `inside-fg-on-field` `justify-start` `leading-[1.55]` `left-1` `left-[-100000px]` `left-[-100px]` `left-[15px]` `left-[25px]` `left-[3px]` `left-[5px]` `max-h-16` `max-h-[50%]` `max-h-full` `max-sm:hidden` `max-w-[94%]` `min-h-11` `min-w-44` `min-w-6` `min-w-[4px]` `mirror-150` `mt-auto` `opacity-100` `overflow-hidden` `overflow-scroll` `overflow-y-scroll` `p-menu` `p-sidebar` `pb-safe` `pb-safe-or-10` `phone:h-auto` `phone:hidden` `phone:pb-safe-offset-1` `phone:py-1` `phone:w-10` `phone:w-16` `phone:w-20` `phone:w-full` `pt-safe` `px-item` `px-safe-top-or-3` `relief-1` `right-[-100px]` `right-[8px]` `ripple` `rounded-2xl` `rounded-concentric-item` `scale-100` `shadow-md` `shadow-xl` `skin-alert` `skin-bubble-back` `skin-bubble-selected` `skin-dock-dot` `skin-dock-dot-active` `skin-grid-item` `skin-launcher` `skin-launcher-item` `skin-launcher-item-selected` `skin-launcher-main` `skin-list` `skin-list-detail-label-selected` `skin-list-label-selected` `skin-menu-bar-label` `skin-page-top` `skin-separator` `skin-side-item` `skin-side-item-selected` `skin-sidebar` `skin-toolbar` `skin-toolbar-label` `skin-tooltip` `sm:px-5` `sm:px-6` `text-black/60` `text-black/80` `text-on-accent` `text-zinc-300` `to-zinc-200` `top-1` `top-24` `top-[15px]` `top-[25px]` `top-[3px]` `top-[40px]` `top-[5px]` `transition-opacity` `transition-transform` | 1 |

### Observed with a browser rule

`absolute` `bg-accent` `bg-blue-600` `bg-field` `bg-line` `bg-raised` `bg-rose-600` `bg-selected-inactive` `bg-sky-200` `bg-slate-800` `bg-zinc-200` `bg-zinc-400` `bg-zinc-50` `bg-zinc-500` `bg-zinc-700` `bg-zinc-900` `border` `border-2` `border-fg` `border-l` `border-line` `border-t` `border-transparent` `flex-1` `flex-col` `flex-row` `flex-wrap` `font-bold` `font-light` `font-medium` `font-mono` `font-semibold` `gap-0.5` `gap-1` `gap-1.5` `gap-2` `gap-2.5` `gap-3` `gap-4` `gap-5` `gap-[4px]` `gap-buttons` `h-0` `h-1` `h-1.5` `h-10` `h-11` `h-2` `h-2.5` `h-20` `h-24` `h-3` `h-3.5` `h-4` `h-5` `h-6` `h-7` `h-8` `h-9` `h-[10px]` `h-[13px]` `h-[14.4px]` `h-[150px]` `h-[152px]` `h-[176px]` `h-[180px]` `h-[18px]` `h-[1px]` `h-[22px]` `h-[26px]` `h-[2px]` `h-[32px]` `h-[38px]` `h-[3px]` `h-[44px]` `h-[48px]` `h-[4px]` `h-[540px]` `h-[60px]` `h-[80px]` `h-[8px]` `h-[9px]` `h-control-sm` `h-full` `hidden` `inset-0` `items-center` `items-end` `justify-between` `justify-center` `justify-end` `leading-none` `left-2` `m-1` `max-w-[480px]` `max-w-full` `min-h-0` `mx-1` `my-1.5` `opacity-50` `overflow-clip` `p-0` `p-1` `p-1.5` `p-2` `p-3` `p-4` `p-6` `p-[10px]` `p-[17px]` `p-[2px]` `p-[3px]` `p-page` `pb-0` `pb-1` `pb-1.5` `pb-2` `pb-3` `pb-4` `pb-5` `pb-[8px]` `pb-[90px]` `pb-safe-or-2` `pb-safe-or-3` `phone:h-6` `phone:h-9` `pl-1` `pl-1.5` `pl-6` `pl-[0px]` `pointer-events-auto` `pointer-events-none` `pt-0.5` `pt-1` `pt-1.5` `pt-10` `pt-16` `pt-2` `pt-24` `pt-3` `pt-4` `pt-5` `pt-6` `pt-[0px]` `pt-[102px]` `pt-[10px]` `pt-[16px]` `pt-[28px]` `px-0.5` `px-1` `px-1.5` `px-2` `px-2.5` `px-3` `px-3.5` `px-4` `px-5` `px-6` `px-7` `px-8` `px-[4px]` `px-sidebar` `px-status` `py-0.5` `py-1` `py-1.5` `py-2` `py-2.5` `py-3` `relative` `right-4` `rounded` `rounded-[2px]` `rounded-[4px]` `rounded-[9px]` `rounded-full` `rounded-lg` `rounded-xl` `self-stretch` `shadow-lg` `shrink-0` `skin-picture` `skin-picture-chosen` `skin-row-sign` `skin-row-sign-minus` `skin-row-sign-open` `skin-row-sign-plus` `skin-status-bar` `skin-window-content` `text-3xl` `text-[10px]` `text-[14px]` `text-[18px]` `text-[31px]` `text-[32px]` `text-[54.5px]` `text-[9px]` `text-accent` `text-center` `text-fg-muted` `text-right` `text-sm` `text-white` `text-xl` `text-xs` `top-0` `top-9` `truncate` `w-0` `w-1` `w-10` `w-11` `w-12` `w-14` `w-18` `w-2` `w-2.5` `w-24` `w-28` `w-3` `w-3.5` `w-32` `w-36` `w-4` `w-40` `w-44` `w-5` `w-52` `w-6` `w-7` `w-8` `w-9` `w-[10px]` `w-[110px]` `w-[118px]` `w-[120px]` `w-[130px]` `w-[13px]` `w-[150px]` `w-[152px]` `w-[17px]` `w-[180px]` `w-[186px]` `w-[1px]` `w-[200px]` `w-[205px]` `w-[220px]` `w-[22px]` `w-[290px]` `w-[2px]` `w-[320px]` `w-[33px]` `w-[360px]` `w-[38px]` `w-[3px]` `w-[48px]` `w-[4px]` `w-[52px]` `w-[56px]` `w-[600px]` `w-[66px]` `w-[68px]` `w-[720px]` `w-[72px]` `w-[84px]` `w-[88px]` `w-[8px]` `w-[96px]` `w-[9px]` `w-full` `w-px` `whitespace-nowrap`

### Additional class candidates from app, kit and compositor source

String matches include inactive paths, default skins and possible identifiers. A trailing * marks a desktop prefix family. Only concrete tokens are tested against numeric utilities.

**No rule found**

`-bottom-1` `-left-1` `-left-2` `-mb-4` `-mx-2` `-mx-card` `-mx-dialog` `-order-*` `-right-1` `-top-1` `-translate-y-[1px]` `@3xl:flex` `@3xl:hidden` `@lg:w-40` `@md:w-[160px]` `@xl:flex-1` `@xl:flex-none` `@xl:flex-row` `@xl:gap-3` `@xl:items-center` `@xl:pl-14` `@xl:w-36` `@xl:w-44` `@xl:w-auto` `active:bg-control` `active:bg-zinc-500` `alpha-add` `alpha-blend` `alpha-multiply` `alpha-opaque` `alpha-premultiplied` `anisotropy-*` `anisotropy-rotation-*` `attenuation-*` `b` `backdrop-saturate-*` `base` `base-*` `basis-*` `bevel-*` `bg-*` `bg-[#34517c]` `bg-[#b5d6fc]` `bg-[#e2cca2]` `bg-accent/30` `bg-accent/40` `bg-accent/60` `bg-black/40` `bg-black/60` `bg-danger` `bg-danger/15` `bg-fg-muted/50` `bg-fg-muted/60` `bg-fg/10` `bg-fg/25` `bg-green-500` `bg-line-strong` `bg-red-500` `bg-selected` `bg-success` `bg-success/15` `bg-titlebar` `bg-warning/15` `bg-white/15` `bg-white/30` `bg-white/40` `bl` `black` `block` `border-*` `border-b-2` `border-b-4` `border-b-[1.5px]` `border-black/70` `border-color` `border-control-line` `border-fg-faint` `border-l-2` `border-l-4` `border-r-4` `border-r-[1.5px]` `border-red-500` `border-t-4` `border-warning` `border-white` `border-white/80` `bottom` `bottom-0` `bottom-1` `bottom-[-3px]` `bottom-full` `br` `clearcoat-*` `clearcoat-roughness-*` `cols-*` `content-r` `contrast-more` `cull-back` `cull-front` `cull-none` `cursor-*` `dark` `dark:bg-slate-800` `delay-*` `depth-bias-*` `desktop` `desktop:h-safe-top-or-3` `diffuse-transmission-*` `double-sided` `drop-shadow-*` `duration-*` `ease-in` `ease-in-out` `ease-linear` `ease-physics-spring` `ease-physics-spring-bouncy` `ease-physics-spring-soft` `ease-physics-spring-stiff` `ease-spring` `ease-spring-bouncy` `ease-spring-soft` `ease-spring-stiff` `edge-*` `edge-on-` `emerge-*` `emissive-*` `film-*` `first` `flex-auto` `flex-col-reverse` `flex-initial` `flex-nowrap` `flex-row-reverse` `flex-wrap-reverse` `focus:outline-none` `fog-disabled` `fog-enabled` `font-black` `font-book` `font-extrabold` `font-extralight` `font-family` `font-normal` `font-size` `font-thin` `font-variation-settings` `font-weight` `format-rgb10a2unorm` `format-rgba16float` `format-rgba32float` `format-rgba8unorm` `format-rgba8unorm-srgb` `from-address` `from-card` `from-device` `from-kind` `from-name` `from-time` `full` `gap-*` `gap-stack` `gap-tool` `gap-x-0.5` `gap-x-2` `gap-x-3` `gap-x-8` `gap-y-1` `gap-y-4` `glass-shadow-*` `glass-tint-*` `grid` `h-*` `h-auto` `h-toolbar-sm` `inline-flex` `inset` `inset-y-0` `inside-fg-normal` `invisible` `ior-*` `italic` `items-stretch` `justify-around` `justify-evenly` `justify-stretch` `l` `last` `leading-*` `leading-[1.25]` `leading-[1.42]` `left` `left-1/3` `left-2/3` `left-3` `left-8` `left-[-6px]` `left-[2px]` `left-top` `lg` `lg:flex-1` `lg:flex-row` `lg:w-72` `light` `line-through` `lit` `loose` `m` `max-h-*` `max-h-24` `max-h-32` `max-h-40` `max-h-48` `max-h-60` `max-h-72` `max-h-[40px]` `max-w-*` `max-w-[78%]` `max-w-[85%]` `max-w-xs` `mb` `mb-2` `md` `md:flex` `md:flex-row` `md:hidden` `metallic-*` `min-h-*` `min-h-9` `min-w-*` `min-w-[18px]` `mirror-*` `ml` `ml-10` `ml-px` `motion-reduce` `motion-safe` `mr` `mt` `mt-0.5` `mt-1` `mt-1.5` `mt-20` `mt-px` `multicolor` `mx` `mx-4` `my` `my-1` `no-underline` `none` `normal` `not-italic` `opacity-*` `opacity-0` `opacity-40` `opacity-60` `opacity-70` `opacity-80` `order-*` `order-depth-bias` `order-none` `order-scale-*` `order-translate-z` `overflow-visible` `overflow-x-clip` `overflow-x-hidden` `overflow-x-visible` `overflow-y-clip` `overflow-y-hidden` `overflow-y-visible` `p-*` `p-card` `p-px` `pb-*` `pb-safe-offset-10` `pb-safe-or-5` `pb-safe-or-page` `phone` `phone:flex` `phone:flex-none` `phone:flex-wrap` `phone:h-11` `phone:h-12` `phone:max-w-none` `phone:w-11` `phone:w-28` `pl-*` `pl-safe-offset-3` `pr-*` `pr-safe-offset-4` `pt-*` `pt-safe-offset-2` `px` `px-*` `px-card` `px-dialog` `px-safe` `py-*` `py-safe-offset-4` `r` `reflectance-*` `refraction-*` `relaxed` `right` `right-1` `right-2` `right-3` `right-[-4px]` `right-[-7px]` `right-[2px]` `ring-*` `rotate-*` `rotate-45` `rotate-x-*` `rotate-y-*` `rotate-z-*` `roughness-*` `rounded-*` `rounded-3xl` `rounded-b-3xl` `rounded-bl-2xl` `rounded-br-2xl` `rounded-check` `rounded-control` `rounded-r-[1px]` `rounded-tl-2xl` `rounded-tr-2xl` `rows-*` `scale-*` `scale-[0.93]` `scale-x-*` `scale-y-*` `scale-z-*` `screen` `scrollback-*` `self-auto` `self-baseline` `self-center` `self-end` `shadow` `shadow-*` `shadow-2xl` `shadow-inner` `shadow-none` `shadow-sm` `shrink` `size-*` `skin-*` `skin-bottom-bar` `skin-bottom-bar-item` `skin-bottom-bar-item-selected` `skin-bubble` `skin-bubble-accent` `skin-bubble-accent-label` `skin-bubble-danger` `skin-bubble-danger-label` `skin-bubble-disabled` `skin-bubble-hover` `skin-bubble-label` `skin-bubble-label-disabled` `skin-bubble-pressed` `skin-bubble-quiet` `skin-bubble-raised` `skin-bubble-solid` `skin-bubble-solid-disabled` `skin-bubble-toned-hover` `skin-bubble-toned-pressed` `skin-button` `skin-button-danger` `skin-button-danger-disabled` `skin-button-danger-hover` `skin-button-danger-label` `skin-button-danger-label-disabled` `skin-button-danger-pressed` `skin-button-disabled` `skin-button-focus` `skin-button-ghost` `skin-button-ghost-disabled` `skin-button-ghost-hover` `skin-button-ghost-label` `skin-button-ghost-label-disabled` `skin-button-ghost-pressed` `skin-button-hover` `skin-button-label` `skin-button-label-disabled` `skin-button-label-pressed` `skin-button-pressed` `skin-button-primary` `skin-button-primary-disabled` `skin-button-primary-hover` `skin-button-primary-label` `skin-button-primary-label-disabled` `skin-button-primary-pressed` `skin-button-row` `skin-button-row-disabled` `skin-button-row-hover` `skin-button-row-label` `skin-button-row-label-disabled` `skin-button-row-label-pressed` `skin-button-row-pressed` `skin-button-sign` `skin-button-sign-disabled` `skin-card` `skin-card-button` `skin-card-button-label` `skin-checkbox` `skin-checkbox-disabled` `skin-checkbox-hover` `skin-checkbox-mixed` `skin-checkbox-on` `skin-checkbox-on-hover` `skin-checkbox-sign` `skin-control-disabled` `skin-control-label` `skin-control-label-disabled` `skin-desktop-icon` `skin-desktop-icon-label` `skin-desktop-icon-label-selected` `skin-desktop-icon-selected` `skin-desktop-icon-text` `skin-desktop-icon-text-selected` `skin-desktop-name` `skin-desktop-name-plate` `skin-document-tab` `skin-document-tab-bar` `skin-document-tab-bar-side` `skin-document-tab-bubble` `skin-document-tab-bubble-dragged` `skin-document-tab-bubble-hover` `skin-document-tab-bubble-item` `skin-document-tab-bubble-solid` `skin-document-tab-button` `skin-document-tab-button-hover` `skin-document-tab-dragged` `skin-document-tab-hover` `skin-document-tab-selected` `skin-document-tab-sign` `skin-document-tab-sign-hover` `skin-drag-file` `skin-field` `skin-field-bubble` `skin-field-bubble-focus` `skin-field-disabled` `skin-field-focus` `skin-field-inline` `skin-field-search` `skin-field-search-focus` `skin-floating` `skin-floating-list` `skin-floating-panel` `skin-floating-panel-close` `skin-floating-panel-close-hover` `skin-floating-panel-close-pressed` `skin-floating-panel-content` `skin-floating-panel-label` `skin-floating-panel-sign` `skin-floating-panel-title` `skin-focus-ring` `skin-font-well` `skin-font-well-active` `skin-font-well-disabled` `skin-font-well-hover` `skin-form-grip` `skin-form-group` `skin-form-group-note` `skin-form-group-title` `skin-form-label` `skin-form-note` `skin-form-row` `skin-form-row-held` `skin-form-separator` `skin-grid-selected` `skin-group` `skin-group-back` `skin-group-box` `skin-group-disabled` `skin-group-first` `skin-group-idle` `skin-group-item` `skin-group-last` `skin-group-line` `skin-group-lines` `skin-group-only` `skin-group-selected` `skin-group-solid` `skin-group-solid-disabled` `skin-keyboard` `skin-keyboard-key` `skin-keyboard-key-pressed` `skin-keyboard-key-primary` `skin-keyboard-key-primary-pressed` `skin-keyboard-key-special` `skin-keyboard-preview` `skin-launcher-header` `skin-launcher-pins` `skin-launcher-side` `skin-list-header` `skin-list-header-cell` `skin-list-header-cell-selected` `skin-list-header-line` `skin-list-item` `skin-list-selected-inactive` `skin-menu` `skin-menu-arrow` `skin-menu-arrow-active` `skin-menu-arrow-disabled` `skin-menu-bar-item-active` `skin-menu-item` `skin-menu-item-active` `skin-menu-item-keys` `skin-menu-item-keys-active` `skin-menu-item-keys-disabled` `skin-menu-item-label` `skin-menu-item-label-active` `skin-menu-item-label-danger` `skin-menu-item-label-disabled` `skin-menu-item-plain` `skin-menu-plain` `skin-menu-separator` `skin-menu-title` `skin-menu-title-close` `skin-menu-title-label` `skin-navigation` `skin-navigation-arrow` `skin-navigation-button` `skin-navigation-button-disabled` `skin-navigation-button-hover` `skin-navigation-button-pressed` `skin-navigation-sign` `skin-navigation-sign-disabled` `skin-overview` `skin-overview-close` `skin-overview-mini` `skin-overview-name` `skin-overview-name-current` `skin-overview-new-space` `skin-overview-ring` `skin-overview-space` `skin-overview-space-current` `skin-overview-space-over` `skin-overview-title` `skin-overview-title-text` `skin-panel-corner` `skin-panel-taskbar` `skin-popover` `skin-progress-fill` `skin-progress-fill-error` `skin-progress-fill-paused` `skin-progress-rest` `skin-progress-track` `skin-prompt` `skin-pull-down` `skin-pulldown` `skin-pulldown-active` `skin-pulldown-sign` `skin-radio` `skin-radio-hover` `skin-radio-on` `skin-radio-on-hover` `skin-radio-sign` `skin-scroll-anchor` `skin-scroll-bar` `skin-scroll-bar-horizontal` `skin-scroll-button` `skin-scroll-button-disabled` `skin-scroll-button-horizontal` `skin-scroll-button-pressed` `skin-scroll-corner` `skin-scroll-grip` `skin-scroll-grip-horizontal` `skin-scroll-knob` `skin-scroll-knob-pressed` `skin-scroll-sign` `skin-scroll-sign-disabled` `skin-scroll-sign-down` `skin-scroll-sign-left` `skin-scroll-sign-right` `skin-scroll-sign-up` `skin-scroll-thumb` `skin-scroll-thumb-hidden` `skin-scroll-thumb-horizontal` `skin-scroll-thumb-hover` `skin-scroll-thumb-pressed` `skin-scroll-track` `skin-scroll-track-empty` `skin-scroll-track-horizontal` `skin-scroll-track-idle` `skin-segmented` `skin-segmented-first` `skin-segmented-hover` `skin-segmented-item` `skin-segmented-label` `skin-segmented-label-hover` `skin-segmented-label-selected` `skin-segmented-last` `skin-segmented-selected` `skin-select` `skin-select-bubble` `skin-select-bubble-hover` `skin-select-button` `skin-select-disabled` `skin-select-focus` `skin-select-hover` `skin-select-label` `skin-select-list` `skin-select-list-item` `skin-select-sign` `skin-select-sign-disabled` `skin-select-sign-up` `skin-sheet` `skin-shelf` `skin-shelf-glow` `skin-shelf-over` `skin-shelf-slot` `skin-slider-done` `skin-slider-done-plain` `skin-slider-face` `skin-slider-face-ticks` `skin-slider-fill` `skin-slider-fill-hover` `skin-slider-fill-part` `skin-slider-grip` `skin-slider-grip-ticks` `skin-slider-knob` `skin-slider-knob-ticks` `skin-slider-mark` `skin-slider-rest` `skin-slider-tick` `skin-slider-ticks` `skin-slider-track` `skin-snap` `skin-snap-picker` `skin-snap-tile` `skin-snap-tile-chosen` `skin-snap-tile-other` `skin-start-button` `skin-start-button-hover` `skin-start-button-pressed` `skin-stepper` `skin-stepper-arrow` `skin-stepper-arrow-disabled` `skin-stepper-arrow-down` `skin-stepper-arrow-up` `skin-stepper-button` `skin-stepper-button-hover` `skin-stepper-disabled` `skin-stepper-side` `skin-stepper-sign` `skin-stepper-sign-disabled` `skin-stepper-value` `skin-switch` `skin-switch-button` `skin-switch-button-on` `skin-switch-button-pressed` `skin-switch-hover` `skin-switch-knob` `skin-switch-knob-on` `skin-switch-led` `skin-switch-led-on` `skin-switch-on` `skin-switch-on-hover` `skin-switcher` `skin-switcher-item` `skin-switcher-item-active` `skin-switcher-text` `skin-switcher-text-active` `skin-tab` `skin-tab-bar` `skin-tab-first` `skin-tab-front` `skin-tab-hover` `skin-tab-label` `skin-tab-label-hover` `skin-tab-label-selected` `skin-tab-last` `skin-tab-left` `skin-tab-left-hover` `skin-tab-left-selected` `skin-tab-page` `skin-tab-right` `skin-tab-right-hover` `skin-tab-right-selected` `skin-tab-selected` `skin-taskbar` `skin-taskbar-button` `skin-taskbar-button-attention` `skin-taskbar-button-hover` `skin-taskbar-button-pressed` `skin-tile` `skin-tile-box` `skin-tile-button` `skin-tile-group` `skin-tile-line` `skin-tile-on` `skin-tile-pressed` `skin-titlebar` `skin-titlebar-active` `skin-titlebar-bubble` `skin-titlebar-bubble-active` `skin-titlebar-lines` `skin-titlebar-lines-active` `skin-titlebar-menu` `skin-titlebar-menu-sign` `skin-titlebar-menu-sign-active` `skin-titlebar-text` `skin-titlebar-text-active` `skin-titlebar-title` `skin-titlebar-title-active` `skin-titlebar-wide` `skin-titlebar-wide-active` `skin-titlebar-wide-bar` `skin-titlebar-wide-bar-active` `skin-titlebar-wide-sides` `skin-titlebar-wide-sides-active` `skin-toolbar-caption` `skin-toolbar-caption-disabled` `skin-well` `skin-well-active` `skin-well-bubble-active` `skin-well-disabled` `skin-window` `skin-window-active` `skin-window-button` `skin-window-button-close` `skin-window-button-close-hover` `skin-window-button-close-inactive` `skin-window-button-close-pressed` `skin-window-button-hover` `skin-window-button-inactive` `skin-window-button-maximize` `skin-window-button-maximize-hover` `skin-window-button-maximize-inactive` `skin-window-button-maximize-pressed` `skin-window-button-menu` `skin-window-button-minimize` `skin-window-button-minimize-hover` `skin-window-button-minimize-inactive` `skin-window-button-minimize-pressed` `skin-window-button-pressed` `skin-window-content-line` `skin-window-dot` `skin-window-dot-active` `skin-window-frame` `skin-window-frame-active` `skin-window-frame-box` `skin-window-frame-filled` `skin-window-frame-mark` `skin-window-frame-mark-level` `skin-window-handle` `skin-window-handle-resting` `skin-window-menu-bar` `skin-window-menu-sign` `skin-window-menu-sign-inactive` `skin-window-scrim` `skin-window-sign` `skin-window-sign-inactive` `skin-window-sign-line` `skin-window-sign-line-inactive` `skin-window-sign-on` `skin-window-strip` `skin-window-strip-inactive` `skin-window-strip-line` `skin-window-strip-line-inactive` `skin-window-tray` `sm` `snug` `t` `text-*` `text-4xl` `text-[#0a5fc2]` `text-[#1d1d1f]` `text-[#43372a]` `text-[#6e6e73]` `text-[#7fb2f5]` `text-[#806f59]` `text-[#8f4f12]` `text-[#98989f]` `text-[#d6d6da]` `text-area` `text-black` `text-class` `text-editing` `text-editing-r` `text-field` `text-justify` `text-left` `text-shadow` `text-shadow-*` `text-shadow-none` `text-warning` `text-white/80` `text-zinc-900` `thickness-*` `tight` `tl` `to-day` `to-time` `top` `top-1/3` `top-2` `top-2/3` `top-3` `top-8` `top-[-2px]` `top-[-4px]` `top-[-6px]` `top-[56px]` `tr` `transform-3d` `transform-flat` `transition` `transition-all` `transition-colors` `transition-none` `translate-x` `translate-x-*` `translate-y` `translate-y-*` `translate-z-*` `transmission-*` `transparent` `underline` `unlit` `w-*` `w-1/3` `w-auto` `white` `whitespace-normal` `x` `xl` `xs` `y`

**Rule found**

`gap-6` `gap-[2px]` `gap-[3px]` `gap-[9px]` `h-0.5` `h-12` `h-14` `h-16` `h-56` `h-60` `h-[106px]` `h-[12px]` `h-[14px]` `h-[16px]` `h-[23px]` `h-[34px]` `h-[52px]` `h-[5px]` `h-[64px]` `h-[6px]` `h-[70px]` `h-[72px]` `h-[76px]` `max-w-56` `max-w-[200px]` `max-w-[220px]` `max-w-[320px]` `max-w-[720px]` `p-2.5` `p-5` `pb-0.5` `pb-6` `pb-8` `pb-[4px]` `pb-[6px]` `pl-2` `pl-3` `pl-4` `pl-9` `pl-[108px]` `pl-[3px]` `pr-1` `pr-2` `pr-3` `pt-[6px]` `pt-[7px]` `px-[3px]` `py-10` `py-4` `py-8` `py-[10px]` `rounded-[14px]` `rounded-[3px]` `rounded-[5px]` `text-[12px]` `text-[13px]` `text-[28px]` `text-danger` `w-1.5` `w-16` `w-20` `w-56` `w-60` `w-72` `w-[104px]` `w-[11px]` `w-[14px]` `w-[16px]` `w-[190px]` `w-[260px]` `w-[264px]` `w-[28px]` `w-[440px]` `w-[57px]` `w-[5px]` `w-[64px]`

## Unbound property names

This second pass catches literals outside the typed inventory. These can be request, event or saved-state keys as well as properties. Identical spellings across kinds are not interchangeable. Use the CSV for the full index including overlapping names.

App and kit emission candidates (461 names in total) without a matching property name

`about` `account` `actions` `address` `after` `again` `agent` `all` `all-of` `allowed` `answer` `artist` `audio` `base` `bcc` `before` `book` `button` `by` `calendar` `camera` `cc` `checks` `chosen` `client` `client-x` `client-y` `clipboard` `clock` `code` `column` `command` `completed` `control-radius` `conversation` `country` `covers-desktop` `date` `day` `days` `delta-x` `delta-y` `draft` `draws` `due` `dx` `dy` `end` `error` `fields` `file` `first-day` `flag` `flagged` `force` `foreign` `forever` `forget-password` `full-resolution` `groups` `handled` `hold` `host` `how` `id` `ids` `incoming` `keyboard-navigation` `known` `language` `lat` `leaving` `length` `limit` `lines` `link` `list` `local` `lon` `match-width` `message` `message-id` `more` `network` `new-photo` `next` `off` `offer` `on` `on-metered` `open` `over` `paragraph` `part` `password` `permission` `phase` `photo` `places` `pointer-id` `process` `provider` `ranges` `rate` `readable` `reason` `remind` `removed` `repeat` `reply` `reset` `revision` `role` `row` `rules` `screen` `seconds` `secrets` `session` `set` `shared-folder-writable` `shows` `signature` `since` `start` `start-from-cd` `subject` `symbols` `sync` `tags` `takes` `temperature` `text-editing` `threads` `to` `token` `units` `unverified` `uri` `used-by` `vault` `voice` `was` `what` `who` `whole` `window-radius` `without` `zone`

### Desktop reader candidates by service

A service may handle multiple kinds and messages. Entries below are absent from the corresponding provider’s typed rows. A match here is a lead, not proof of an ignored control property.

- **apps** `action` `app` `error` `from` `handled` `paths` `pid` `process` `restarts` `screen` `seat` `service` `type` `unlisted` `url` `window`
- **characters** `action` `button` `caret` `caret-index` `code` `key` `mod-alt` `mod-ctrl` `mod-meta` `mod-shift` `of` `off` `primary` `purpose` `seat` `target` `type` `value`
- **controls** `button` `by` `client-x` `client-y` `code` `content-height` `delta-x` `delta-y` `device` `drag` `in` `key` `kind` `max-height` `mod-alt` `mod-ctrl` `mod-meta` `mod-shift` `open` `over` `phase` `pointer-id` `pointer-type` `repeat` `scroll-overflow-x` `scroll-overflow-y` `target` `to` `types` `viewport-height` `viewport-width` `x` `y`
- **files** `action` `apps` `asks` `branch` `button` `buttons` `can` `checked` `chosen` `column` `data` `done` `drag` `entered` `error` `hidden` `icon` `key` `kind` `message` `mod-alt` `mod-ctrl` `mod-meta` `mod-shift` `modeless` `nested` `over` `paths` `place` `pointer-id` `primary` `quick` `repository` `resizing` `scheme` `seat` `selected` `sidebar` `sure` `target` `text` `total` `types` `value` `version` `work`
- **folders** `folder` `on` `places` `to`
- **fonts** `active` `current` `from` `height` `index` `key` `kind` `mod-ctrl` `mod-meta` `path` `paths` `script` `seat` `selected` `solid` `text` `value` `window` `x` `y`
- **icons** `background` `icon-colors` `inline` `set`
- **media** `by` `error` `frame` `target` `value`
- **menus** `error`
- **messages** `conversation` `file` `limit` `message` `on` `paths` `reply` `text` `value` `with`
- **pickers** `active` `app-id` `at` `button` `checked` `client-x` `client-y` `copies` `delta` `error` `for` `frame` `from-device` `gray` `key` `kind` `max-height` `mod-ctrl` `mod-shift` `name` `number` `per-sheet` `pointer-type` `scale` `seat` `solid` `text` `to` `uncollated` `window` `x` `y`
- **popups** `button` `buttons` `client-x` `client-y` `content-height` `delta-x` `device` `key` `mod-alt` `screen` `scroll-x` `strong`
- **preview** `checks` `kind` `phase` `scale` `source` `type`
- **share** `apps` `checked` `entered` `error` `key` `order` `primary` `value` `web`
- **text** `actions` `around` `button` `by` `code` `cursor` `drag` `end` `error` `extend` `for` `from` `how` `index` `key` `link` `mod-alt` `mod-ctrl` `mod-meta` `mod-shift` `name` `other` `over` `paragraph` `path` `plain` `primary` `ranges` `search-sign` `seat` `style` `tap` `target` `text` `text-editing` `to` `type` `types` `x`
- **together** `again` `at` `clock` `collated` `copies` `copy` `data` `epoch` `error` `from` `gray` `have` `inline` `job` `joining` `mistake` `more` `name` `own` `paper` `path` `position` `printer` `reason` `remote` `seconds` `secret` `sides` `size` `text` `types` `unset` `upto` `value` `values` `volume`
- **transfer** `ask` `link` `near` `paths` `quiet` `seat` `to` `transfer` `value`
- **versions** `height` `id` `key` `mod-ctrl` `mod-meta` `seat` `selected` `value` `width`
- **webview** `about` `accent` `all` `button` `buttons` `by` `code` `color-scheme` `data` `delta` `effects` `error` `for` `frame` `inline` `key` `mod-alt` `mod-ctrl` `mod-meta` `mod-shift` `name` `over` `path` `paths` `phase` `plain` `pointer-type` `position` `primary` `reason` `repeat` `seat` `style` `text` `type` `types` `value` `x` `y`
- **windows** `action` `app` `button` `cancelled` `client-x` `client-y` `code` `current` `delta-y` `desktops` `edges` `for` `hidden` `home` `key` `kind` `mod-alt` `mod-ctrl` `mod-meta` `mod-shift` `needs-token` `on` `on-draggable` `phase` `pid` `pointer-type` `screen` `screens` `seat` `shown` `style` `tap` `target` `to` `token` `type` `value`
