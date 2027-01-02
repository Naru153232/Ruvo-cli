# Ruvo の書き方（AI と人のための早見表）

Ruvo のアプリは TypeScript、TSX、CSS で書きます。画面は `src/App.tsx` の default export に書きます。最初に実行する `src/index.ts` が `render(App)` で表示します（`ruvo.config.ts` の `entry`。省略時は `src/App.tsx`）。Provider と最初の読み込みは `App.tsx` に書きます。
書き方は React に似ていますが、React でも React Native でもありません。アプリのコードで `react` や `react-native` は読み込まず、npm の UI ライブラリも使いません。画面を持たない npm ライブラリは `import` して使えます。ただし `lucide-react` や `react-icons` などの SVG のアイコン集は、インストールして import すれば全 OS で表示できます。

## 最小の例

```tsx
import { Button, Input, Text, View, state, type JSXElement } from "ruvo";

import "./App.css";

export default function App(): JSXElement {
	const name = state("");

	return (
		<View className="screen" gap={8}>
			<Input aria-label="名前" value={name.value} onChange={(event) => (name.value = event.value)} />
			<Text>こんにちは、{name.value}</Text>
			<Button onPress={() => (name.value = "")}>消す</Button>
		</View>
	);
}
```

## 間違えやすいところ

| 書かない | Ruvo の書き方 |
|---|---|
| `<div>` `<span>` `<img>` `<button>` | `View` `Text` `Image` `Button` |
| `onChange={(e) => e.target.value}`、`onChangeText` | `onChange={(event) => event.value}` |
| `<input type="checkbox">` | `<Checkbox checked={v} onChange={(next) => …} />` |
| `StyleSheet.create` | `.css` ファイルと `className`。`style` はオブジェクトか文字列（数値は px） |
| `count` を直接読み書き | `state` は `count.value`、`useState` は `[値, 更新する関数]` |
| `list.value.push(x)` | `list.value = [...list.value, x]`（中身を書き換えても描き直さない） |
| 条件の中で `state` や `useState` などのフック | コンポーネントの中では毎回同じ順序で呼ぶ |

- フォーカスとスクロールは `ref` で操作します（`const list = useRef<ElementHandle | null>(null)` を `<ScrollView ref={list}>` に渡し、`list.current?.scrollToEnd()`）。`focus()`、`blur()`、`scrollTo({ y: 0 })` もあります。
- 型は `ruvo` から読み込みます。戻り値は `JSXElement`、子は `ReactNode` か `PropsWithChildren<P>`、部品は `FC<P>`、スタイルは `CSSProperties`、参照は `Ref<T>` と `RefObject<T>`、属性は `ViewProps` `TextProps` `ButtonProps` `InputProps` `ImageProps` など、イベントは `ClickEvent` `InputEvent` `PointerEvent` などです。`ruvo/jsx-runtime` は読み込みません。
- `onPress` と `onClick` はクリックとタップです。`disabled` で止めます。
- 並びが変わる要素には `key` を付けます。
- 簡略化した属性 `center` `gap` `padding` `size` `weight` はどの要素でも使えます。
- アイコンだけのボタンや入力欄には `aria-label` を付けます。
- CSS は[CSS 対応表](css-compatibility.md) にあるものを使います。`background-image: url()`、`@layer`、`perspective` と `rotateY()` などの奥行きのある変形も使えます。
- 端末ごとの見た目は `@media (platform: ios)`（`mobile` `desktop` `macos` なども可）か、`App.ios.css` / `App.ios.module.css` を元の CSS の隣に置く。import は元のファイルだけ。
- クラス名を分けたいときは `import styles from "./App.module.css"` と `className={styles.container}`。
- `fetch`、`URL`、`crypto.randomUUID()`、`AbortController`、`TextEncoder` はどの OS でも使えます。宛先は `https` です。`http://` と `ws://` は `ruvo.config.ts` に `allowHttp: true` を書いたときだけ使えます（docs/use/network.md）。DOM、`window`、`localStorage`、ファイル操作などの Node の API はありません。画面を持たない npm ライブラリ（axios、zod、uuid など）はそのまま import できます（docs/use/npm-libraries.md）。

## 部品（`ruvo` から読み込む）

表の props のほかに、`className`、`style`、`aria-*` などの共通の属性を指定できます。共通の属性は React Native の `View` と同じ名前で書けます（一覧は docs/use/view.md）。部品の中の部分は `classNames={{ thumb: s.thumb }}` や `styles={{ knob: {...} }}` で変えられます（部分の名前は docs/use/parts.md）。`Tab.View`、`Pager`、`Markdown`、ネイティブスタックの `Navigator` にも指定できます。入力欄の案内の文字は `input::placeholder`、選んだ範囲は `::selection`、スクロールバーの色は `scrollbar-color` で変えます。

- 押す操作: `onPress` `onPressIn` `onPressOut` `onLongPress` `delayLongPress` `hitSlop` `pressRetentionOffset` `disabled`
- マウスと指: `onHoverIn` `onHoverOut` `onPointerDown` `onTouchStart` `pointerEvents` と、`onStartShouldSetResponder` などの Responder
- 配置とフォーカス: `onLayout` `id` `testID` `focusable` `nextFocusDown` `onFocus` `onBlur`
- 読み上げ: `accessible` `role` `aria-*` `lang` `accessibilityActions` `onAccessibilityAction`。`accessibilityLabel` などの名前でもよい

| 部品 | 主な props |
|---|---|
| `View` `Text` `Button` | `onPress`。`Button` は `title` `color` でもよい |
| `Markdown` | `source`（または子の文字列） `onLinkPress(href)` `resolveImage(src)` `renderCode` `renderHeading` `copyable` `highlight`。説明文や記事は、部品を並べずに Markdown で書ける。解析だけなら `parseMarkdown(source)` |
| `Pressable` | `style` と `children` に `({ pressed, hovered, focused }) => ...` を書ける |
| `TouchableOpacity` / `TouchableHighlight` | 押している間の見た目。`activeOpacity`（Opacity の既定は 0.2）、`underlayColor`（Highlight の背景色） |
| `PanResponder` | `PanResponder.create({ onMoveShouldSetPanResponder, onPanResponderMove, onPanResponderRelease }).panHandlers` を `View` に渡す。第2引数に `dx` `dy` `vx` `vy` |
| `Text`(追加) | `numberOfLines` `ellipsizeMode` `selectable` `selectionColor` `allowFontScaling` `maxFontSizeMultiplier` |
| `Input` | `value` `onChange(event)` `placeholder` `type` `autoFocus` `readOnly` `maxLength` |
| `TextArea` | `value` `onChange(event)` `placeholder` `rows` |
| `Input` `TextArea`(追加) | `defaultValue` `onChangeText(text)` `onSubmitEditing` `onEndEditing` `onSelectionChange` `selection` `submitBehavior` `editable` `secureTextEntry` `keyboardType` `selectTextOnFocus` `clearTextOnFocus` `placeholderTextColor` `cursorColor` |
| `Image` | `src`（`import` した画像か https）か `source` `alt` `resizeMode` `tintColor` `blurRadius` `width` `height` `onLoadStart` `onLoad` `onError` `onLoadEnd` |
| `ImageBackground` | `Image` の属性 `imageStyle` と子 |
| `Video`（`ruvo/video`） | `src` `autoPlay` `paused` `loop` `muted` `volume` `rate` `resizeMode` `onLoad` `onProgress` `onPlay` `onPause` `onEnded` `onError` `onReady` |
| `Icon` | `src` `size` `label`（画像ファイル用） |
| npm のアイコン | `import { Camera } from "lucide-react"` と書き、`size` `color` `aria-label` を渡す。`Icon` で包まない |
| `Row` `Column` `Stack` `Container` `Spacer` `Divider` | 並べ方の箱（`Row`/`Column` は `align` `justify` `wrap`、`Spacer` は `size`、`Divider` は `thickness` `color` `inset`） |
| `Grid` | `columns` `rows` `columnGap` `rowGap` |
| `ScrollView` | `horizontal` `contentContainerStyle` `scrollEnabled` `pagingEnabled` `snapToInterval` `showsVerticalScrollIndicator` `keyboardDismissMode` `stickyHeaderIndices` `onScroll` |
| `GlassContainer` | `spacing`（この距離より近い中の `GlassView` を 1 つの形につなげる） |
| `GlassView` | `variant` `tint` `interactive`（触れると反応） |
| `GlassPanel` | 非推奨（次の版で削除）。`GlassView` の中に `Text` で見出しを置く |
| `KeyboardAvoidingView` | `View` と同じ。`type KeyboardAvoidingViewProps` |
| `SafeAreaView` | `edges` |
| `SplashView` | `visible` `animation` `exit` `duration` `onDismiss` (動きは `Animated` と同じ名前)。子がなければアプリのアイコンを中央に表示（起動画面） |
| `RefreshView` | `refreshing` `onRefresh` `tintColor` `title` `enabled` |
| `List` | `data` `renderItem` `keyExtractor` `ListHeaderComponent` `ItemSeparatorComponent` `numColumns` |
| `VirtualList` | `List` の props と `itemSize` `height` `onEndReached` `onRefresh` `refreshing` `inverted` `initialScrollIndex`、`ref` の `scrollToIndex`（件数が多い一覧。`height` と `itemSize` は省ける。高さは CSS の class か `flex: 1`、行の大きさは中身の CSS） |
| `SectionList` | `sections={[{ title, data }]}` `renderItem` `renderSectionHeader` |
| `Checkbox` `Radio` `Switch` | `checked` `onChange(next)` `color`（`Switch` は `trackColor` `thumbColor`）。OS の部品があればそれで表示し、`native={false}` で Ruvo が描く（`Slider` `Progress` `Select` `DatePicker` なども同じ） |
| `SegmentedControl` `Stepper` `PageControl` | `options` `value` / `value` `min` `max` `step` / `count` `index`、`onChange(next)` |
| `Slider` | `value` `min` `max` `step`（数値以外は `values={["S", "M", "L"]}`） `onChange(next)` `onSlidingComplete` `inverted` |
| `Progress` / `Spinner` | `value` `max` `indeterminate` `color` `variant="circular"` / `aria-label` `size` `animating` |
| `Select` | `options={[{ value, label, disabled }]}` `value` `onChange(next)` `placeholder` `onOpen` `onClose` `itemStyle` `display="menu"` |
| `DateTimePicker` `MultiDatePicker` | `value`（`YYYY-MM-DDTHH:MM` / 日付の配列） `onChange(next)`。`DatePicker` `TimePicker` と同じく `display="compact" \| "graphical" \| "wheel"` |
| `WheelPicker` `ComboBox` | `options` `value` `onChange(next)`（`ComboBox` は自由な文字も入力できる） |
| `ColorPicker` | `value`（`#rrggbb`） `onChange(next)` `alpha` |
| `Gauge` `Rating` | `value` `min` `max` `variant` `label` `currentValueLabel` / `value` `max` `onChange(next)` `allowHalf` |
| `SystemButton` `PasteButton` | `title` `variant` `destructive` `onPress` / `onPaste(text)` |
| `Tabs` | 非推奨 (次の版で削除)。`Tab.View` と `Tab.Item` を使う |
| `DatePicker` `TimePicker` | `value`（`YYYY-MM-DD` / `HH:MM`） `onChange(next)` `minimumDate` `maximumDate` `minuteStep` |
| `MonthPicker` | 年月を回して選ぶ。`value`（`YYYY-MM`） `onChange(next)` `minimumDate` `maximumDate` `minYear` `maxYear` `display="compact" \| "wheel"` |
| `Modal` `Dialog` `Sheet` `Drawer` | `visible` `onClose` `animationType` `transparent` `backdropColor`（`Drawer` は `side`） |
| `BottomSheet` | `visible` `onClose` `detents={["auto", "half", "full"]}` `dismissible` `backdrop`（指で引ける面） |
| `ContextMenu` `MenuButton` | `items={[{ label, onPress, disabled, destructive, checked }]}` `title`、`ContextMenu` は `mode="dropdown"` で押すと下に開く。iOS と Android の長押しは要素のプレビューを浮かせる (iOS は OS のメニュー。`preview` で中身を変更、`false` でプレビューなし)。dropdown と `MenuButton` の位置は `placement` (既定 `auto`) |
| `SwipeActions` | `leading` `trailing`（`[{ label, onPress, color, destructive }]`） `fullSwipe`。一覧の行を包む |
| `Popover` `Tooltip` | `visible` `content` `onClose` `placement` `arrow` `glass` / `label`。`Popover` はガラスでも指す要素へしっぽを向ける |
| `Pager` | `index` `onChange(next)` `indicator`（子が 1 ページずつ） |
| `Avatar` `Badge` `Chip` `Card` | `name` `src` `size` / `value` `max` / `label` `selected` `onRemove` / 影の付いた枠 |
| `Accordion` `FloatingButton` `SearchBar` | `title` `open` `defaultOpen` / `label` `icon` `position` / `value` `onChange(next)` `onSearch` `onCancel` `native` |
| `Canvas` | `commands`（図形、文字、画像の配列） |
| `Label` `Link` | `icon` `title` / `href` `title` `onError`（押すと URL を開く文字） |
| `ShareLink`（`ruvo/share-link`） | `url` `text` `title` `onShared` `onError`（共有画面を開くボタン） |
| `FormSection` `LabeledContent` `GroupBox` | `title` `footer`（設定画面の面） / `label` `value` / 見出しと枠 |
| `Toolbar` `ControlGroup` `EmptyState` | `leading` `title` `trailing` `bottom`（iOS はボタンだけの帯を OS の標準の部品にする。`native={false}` で Ruvo が描く） / ボタンをまとめる枠 / `icon` `title` `description` `actions` |
| `TreeView` | `data`（`{ id, label, icon, children }`） `expanded` `onExpandedChange` `selected` `onSelect` |
| `DataTable` | `columns`（`{ key, title, width, align, sortable, render }`） `data` `keyExtractor` `sort` `onSortChange` `selected` `onSelectionChange` |
| `SplitView` | `sidebar` `content` `detail` `inspector` `column` `onColumnChange` `resizable`（広い画面は並べ、狭い画面は1欄） |
| `ViewThatFits` `TimelineView` | 入る最初の子を表示 / `interval` と `children={(date) => …}` |
| `ReorderableList` | `data` `renderItem` `keyExtractor` `onMove(from, to)`（`moveItem` で配列を作り直す） `onDelete` `height`（省くと CSS で決まる高さを使う） |
| `Chart` | `type="bar" \| "line" \| "area" \| "point" \| "pie"` `labels` `series={[{ name, values }]}` `height` `formatValue` |
| `ErrorBoundary` | `fallback={(error, reset) => …}` `onError` |
| `Suspense` | `fallback={…}`（子の読み込みを待つ） |
| `Skeleton` | `width` `height` `radius` `lines`（読み込み中の形） |
| `FeedbackHost` | `showToast` や `confirmDialog` を使うときに画面の根へ置く |

## 状態と機能（`ruvo` から読み込む）

| 名前 | 使い方 |
|---|---|
| `state(初期値)` | `.value` を読み書きする |
| `useState` `useEffect` `useRef` `useMemo` `useCallback` `useReducer` | React と同じ形（`useMemo` と `useCallback` の依存配列は必須） |
| `memo` | 属性が同じ参照の間は子を評価し直さない（関数は `useCallback` で固定する） |
| `createContext` `useContext` | `<Ctx.Provider value={…}>` で囲み、中の部品で読む |
| `computed(fn)` `effect(fn)` `batch(fn)` | 計算値、副作用、まとめて更新 |
| `persisted(key, 初期値)` | 保存する状態。ファイルの直下で作る |
| `useResource(load, deps)` | `{ data, error, loading, reload, read }`。`read()` は下の部品で呼ぶと `Suspense` が待つ |
| `createResource(load)` | `read(key)` `preload(key)` `reload(key)` `remove(key)`。ファイルの直下で作る |
| `lazy(() => import("./X"))` | 遅延読み込みの部品。`preload()`。`Suspense` で囲む。ファイルの直下で作る |
| `createForm({ initial, validate, onSubmit })` | `values` `errors` `set` `setValues` `setError` `touched` `field(name)` `submit` |
| `createI18n` `localeDirection` `createTheme` | 多言語(複数形、`i18n.direction`、言語のタグから書く向きを返す `localeDirection(locale)`、`formatNumber` / `formatCurrency` / `formatDate`)、配色。`createTheme` はファイルの直下で作る |
| `showToast` `alertDialog` `confirmDialog` `promptDialog` | 通知（`position` `glass`、iOS はガラスが既定）、確認（`cancelable` `destructive`）、文字の入力 |
| `Alert.alert(題名, 本文, ボタン)` `ActionSheet.show({ actions })` | OS の警告と操作の一覧。`ActionSheet` は選んだ番号か `null` を返す |
| `useViewport` `animate` `spring` | 画面の大きさ、動き |
| `Animated` | `visible` `animation="fade" \| "fade_from_bottom" など \| "slide_from_right" など \| "zoom" \| "pop" \| "flip"` `exit` `effect="pulse" \| "blink" \| "bounce" \| "shake" \| "swing" \| "spin"` `duration` `delay` `repeat` `onDismiss`。[使い方](use/animation.md)。部品の動きは CSS で変える（`.ruvo-menu-panel` などに `animation` `transition`、消える側は `.ruvo-leaving` を足して別に書く。`none` で無効。OS が描くものは `native={false}`） |
| `openDatabase(name)` `Linking.openURL(url)` | 保存、外部 URL |
| `OS` `Platform` | `Platform.os === OS.IOS`、`Platform.isMobile` / `isDesktop`、`Platform.select({ [OS.MacOS]: a, mobile: b, default: c })` |

## 自分で作るフックとプロバイダー

React と同じ書き方です。`use` で始まる関数はフック、値を配る部品はプロバイダーにします。

```tsx
import { Button, Text, View, createContext, useContext, useState } from "ruvo";
import type { Child } from "ruvo";

/** 数と、1つ増やす関数を返す。 */
function useCounter() {
	const [count, setCount] = useState(0);

	return { count, add: () => setCount((n) => n + 1) };
}

const Counter = createContext<ReturnType<typeof useCounter> | null>(null);

function CounterProvider({ children }: { children?: Child }) {
	return <Counter.Provider value={useCounter()}>{children}</Counter.Provider>;
}

function Panel() {
	const counter = useContext(Counter)!;

	return <Button onPress={counter.add}>{counter.count}</Button>;
}

export default function App() {
	return (
		<CounterProvider>
			<View>
				<Text>カウンター</Text>
				<Panel />
			</View>
		</CounterProvider>
	);
}
```

## ほかの読み込み先

| 読み込み先 | 内容 |
|---|---|
| `ruvo/router` | `Router` `Screen` `router`（画面の移動。`Screen` の `animation` は `default` `none` `fade` `fade-left/right/top/bottom` `slide-left/right/top/bottom` `push-left/right/top/bottom` `zoom` `zoom-out` `pop` `flip` `flip-up` `rotate`（向きは現れる側。ほかの1語は CSS のクラス `.ruvo-screen-名前`、TS では `screenAnimation`。[一覧と作り方](use/screen-animation.md)）、時間は `animationDuration`） |
| `ruvo` | `BottomTab` (`BottomTab.View` `BottomTab.Item`)、`Tab` (`Tab.View` `Tab.Item`)。タブはまずこれを使う。`BottomTab` は iOS で OS のタブバー。`icon` は `import` した画像、URL、`<House />` (npm のアイコン)。`role="search"` と `options` の `search`、`accessory`、`layout`、`minimizeBehavior` がある。切り替えの動きは `animation` (`fade` `shift` など、省略時はなし) |
| `ruvo` | `SymbolView` `isSymbolAvailable` (iOS と macOS の SF Symbols。ほかは `fallback`) |
| `ruvo/native-stack` | `createNativeStackNavigator` (`Navigator` `Screen`)、`useNavigation` `useRoute` `navigation`。アプリの一番上に画面をまとめて登録し、名前で移動する |
| `ruvo/bottom-tabs` | `BottomTabs` (`appearance` `tint` `inactiveTint` `renderTab` `renderBar`) |
| `ruvo/native-tabs` | `isNativeTabBarAvailable`。`NativeBottomTab` と `NativeBottomTabs` は非推奨 (次の版で削除)。`BottomTab` か `BottomTabs` に `appearance="glass"` を指定する |
| `ruvo/events` | `Device.on` `useDeviceEvent` `useDeviceValue`。傾き、加速度、向き、電池、通信、配色、アプリの状態などの端末のイベント（`docs/use/events.md`） |
| `ruvo/video` `ruvo/audio` | 動画、音声 |
| `ruvo/web-view` | `WebView` (`src` `html` `allowedHosts` `allowsLink` `onLoad` `onError` `onNavigate` `onMessage` `onReady` `fallback`)、`isWebViewAvailable`。既にある Web のページを見せる部品。画面は Ruvo の部品で作る（`docs/use/web-view.md`） |
| `ruvo/map` | `MapView` (`region` か `center` と `zoom`、`markers` `polylines` `mapType` `showsUserLocation` `interactive` `onRegionChange` `onMarkerPress` `onPress` `provider` `userLocation` `fallback`)、`isMapAvailable`。全 OS。`provider` は `"native"`（既定。Apple は MapKit、ほかは OpenStreetMap）、`"openstreetmap"`、`{ google: APIキー }`、`{ tiles, attribution }`（`docs/use/map.md`） |
| `ruvo/pdf-view` | `PdfView` (`src` `page` `onPageChange` `scale` `onLoad` `onError` `fallback`)、`isPdfAvailable`。iOS、macOS、Web（`docs/use/pdf-view.md`） |
| `ruvo/preview` | `previewFile(source, { name, title })`、`isPreviewAvailable`。iOS のファイルのプレビュー。押下の中で最初の `await` より前に呼ぶ（`docs/use/preview.md`） |
| `ruvo/apple-sign-in` | `AppleSignInButton` (`scopes` `nonce` `type` `variant` `radius` `disabled` `onSignIn` `onError` `fallback`)、`signInWithApple`、`appleCredentialState`、`isAppleSignInAvailable`。iOS だけ。`identityToken` は必ずサーバーで検証する（`docs/use/apple-sign-in.md`） |
| `ruvo/network` `ruvo/storage` `ruvo/files` | 通信、保存、ファイル |
| `ruvo/websocket` | `Socket.connect(url, { onOpen, onMessage, onError, onClose })` で `wss://` の文字列を送受信（`docs/use/websocket.md`） |
| `ruvo/camera` `ruvo/location` `ruvo/notifications` | カメラ、位置、通知 |
| `ruvo/widgets` | ホーム画面のウィジェット。`<WidgetElement name="today" title="今日" size="small">` を必要な数だけ返す部品を作り、`src/index.ts` の `render()` の隣で `registerWidget(HomeWidgets)` と登録する。設定は不要。中で `useState` と `useEffect` を使える |
| `ruvo/widgets` の追加 | `Widgets.updateTimeline(name, [{ date, content }])` で日時ごとの中身を先に送る。`<WidgetLink href="...">` は押すとその URL で開く |
| `ruvo/widget-actions` | `<WidgetButton action="present">` と `WidgetActions.onAction` / `completeAction` (iOS 17 以降) |
| `ruvo/live-activities` のボタンと予約 | `content.actions` (4 個まで) と `onAction` / `completeAction`。`start` の `startsAt` と `alert` で予約 (iOS 26 以降、`canSchedule()`)。`staleTitle` / `staleSubtitle` |
| `ruvo/window` `ruvo/menu` | デスクトップのウィンドウとメニュー |
| `ruvo/background-tasks` | バックグラウンド処理（iOS、Android、macOS、Windows、Linux） |
| `ruvo/windows-os` | 通知領域、閉じても動かし続けるなど |
| `ruvo/mac-os` | `MacOS`。ツールバー、メニューバーの項目、Dock、色と書体のパネル、印刷（`docs/use/mac-os.md`） |
| `ruvo/testing` | テスト用の代役 (`createCameraMock` など)。`ruvo/camera-mock` などの名前も使える |
| `./native/名前`（拡張子なし） | `src` に置いた Swift、Java、Kotlin、C++ の関数。`import { Greeter } from "./native/Greeter"` して `Greeter.hello()` で呼ぶ。[書き方](use/native-code.md)。UI 部品のクラスは TSX の部品になる（iOS、macOS、Android、Windows）。Web のカスタム要素は `ruvo/native` の `webElement(名前, イベント)`。関数の引数にはコールバックを渡せる。外部ライブラリは `ruvo.config.ts` の `dependencies.android` (Maven) と `dependencies.windows` (NuGet) |

ここにない機能と正確な型は、SDK のソースを読んでください。作成したアプリでは `node_modules/ruvo/src/`、Ruvo のリポジトリでは `packages/ruvo/src/` です。推測で props を足さないでください。

つないだ実機に直接入れて開く（サーバー不要、`docs/use/device-install.md`）: `ruvo build ios --install` / `ruvo build android --install`。

ストアに提出するファイルは次のコマンドで作る（`docs/use/release.md`）。

```sh
ruvo build android --release
ruvo build ios --release
ruvo build ios --release --submit   # 署名は自動。ストアへ送る (android も同じ)
```

アプリの ID と署名は `ruvo.config.ts` の `appId` と `signing` で決め、対象ごとの値や iOS の許可の説明は `ios` などの欄に書く。アプリのアイコンは `icon` に正方形の PNG を 1 枚指定する（`docs/use/app-icon.md`）。アプリ内から切り替えるアイコンは `alternateIcons` に書き、`ruvo/system` の `System.setAppIcon(名前)` を呼ぶ（iOS と Android）（`docs/use/app-signing.md`）。

フォントは直下の `fonts/` に `.ttf` `.otf` `.ttc` を置くだけで開発とビルドに入る。CSS の `font-family` にはフォントの中の書体名を書く（`docs/use/fonts.md`）。

権限は import した SDK から `ruvo build` が自動で書く。Info.plist や AndroidManifest は編集しない。説明文だけ `ruvo.config.ts` の `permissions.messages` で変えられる。

- 公開してよい設定は `.env` に `RUVO_PUBLIC_名前=値` を書き、`ruvo.config.ts` の `publicEnv: ["RUVO_PUBLIC_名前"]` に登録して、`import.meta.env.RUVO_PUBLIC_名前` か `ruvo/env` から読む。未登録の名前は使えない。互換用の `secretEnv` に登録した値も配布物から読める。機密情報はサーバーに置く。

## 確認

型と構文は次のコマンドで確認します。

```sh
ruvo check
```
