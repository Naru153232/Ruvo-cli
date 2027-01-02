// ruvo.config.ts 専用の型。実行用 SDK には含めない。

/** 対象を絞り込むためのプラットフォーム名。ホストの対応状況は ruvo doctor で確認する。 */
export type Platform = "ios" | "android" | "web" | "macos" | "windows" | "linux" | "headless";

/** 秘密鍵や署名情報を含めず、リテラルだけで共有できるプロジェクトの設定。 */
/** 対象ごとの欄で、共通の値を置き換えられる項目。 */
interface Overrides {
	appId?: string;
	name?: string;
	version?: string;
	/** ストアと OS が新旧を比べる通し番号。提出のたびに増やす。 */
	buildNumber?: number;
	icon?: string;
}

/** 許可の画面に出す説明。書いた機能だけを置き換える。 */
export interface PermissionMessages {
	camera?: string;
	location?: string;
	faceId?: string;
	contacts?: string;
	calendar?: string;
	reminders?: string;
	photos?: string;
	photosAdd?: string;
	motion?: string;
}

/** Info.plist の配列や辞書の中でも使える値。 */
export type InfoPlistValue =
	| string
	| boolean
	| number
	| readonly InfoPlistValue[]
	| { readonly [key: string]: InfoPlistValue };

/** Info.plist の項目。よく使う名前は補完に出る。ほかの名前も書ける。 */
export interface InfoPlist {
	NSMicrophoneUsageDescription?: string;
	NSSpeechRecognitionUsageDescription?: string;
	NSBluetoothAlwaysUsageDescription?: string;
	NSLocalNetworkUsageDescription?: string;
	NSLocationAlwaysAndWhenInUseUsageDescription?: string;
	NSUserTrackingUsageDescription?: string;
	NSAppleMusicUsageDescription?: string;
	NSHealthShareUsageDescription?: string;
	NSHealthUpdateUsageDescription?: string;
	NFCReaderUsageDescription?: string;
	ITSAppUsesNonExemptEncryption?: boolean;
	UIBackgroundModes?: readonly string[];
	UIFileSharingEnabled?: boolean;
	UIRequiresFullScreen?: boolean;
	UIStatusBarHidden?: boolean;
	LSApplicationCategoryType?: string;
	LSApplicationQueriesSchemes?: readonly string[];
	UIDeviceFamily?: readonly (1 | 2)[];
	MinimumOSVersion?: string;
	[key: string]: InfoPlistValue | undefined;
}

/** 切り替え用のアイコンは 10 個まで。英小文字で始まる 40 文字以内の名前 (英小文字、数字、_) と PNG の場所。 */
type AlternateIcons = Readonly<Record<string, string>>;
type Splash = { image?: string; backgroundColor?: string };
type Orientation = "portrait" | "landscape";

/** iOS の署名。`identity` と `provisioningProfile` を省くと、Xcode の自動署名になる。 */
interface IosSigning {
	identity?: string;
	provisioningProfile?: string;
	widgetProvisioningProfile?: string;
	/** Apple Developer のアカウントのメールアドレス。 */
	appleId?: string;
	/** Apple Developer のチーム ID。 */
	teamId?: string;
	/** App Store Connect の API キー (.p8) の場所。`apiKeyId`、`apiIssuerId` と一緒に指定する。 */
	apiKey?: string;
	apiKeyId?: string;
	apiIssuerId?: string;
}

/** Android の署名。`keystore` を省くと、アプリごとの鍵を自動で作る。 */
interface AndroidSigning {
	keystore?: string;
	keyAlias?: string;
	/** `--submit` で Google Play に送るサービスアカウントの JSON の場所。 */
	serviceAccount?: string;
}

interface IosOptions extends Overrides {
	alternateIcons?: AlternateIcons;
	splash?: Splash;
	orientation?: Orientation;
	signing?: IosSigning;
	permissions?: PermissionMessages;
	infoPlist?: InfoPlist;
	/** 本体の ID で始まる拡張機能の完全な ID。既定は <appId>.widgets。 */
	widgetBundleId?: string;
	/** アプリ直下に同梱するデータファイルと .bundle の相対パス。 */
	resources?: readonly string[];
	/** App Group の UserDefaults を使う場合に利用理由を申告する。 */
	sharedUserDefaults?: boolean;
	/** 配布する本体で App Attest の production 環境を使う。 */
	appAttest?: boolean;
}

export interface Config {
	/** release は iOS の --release ビルドでのみ適用する。 */
	ios?: IosOptions & { release?: IosOptions };
	android?: Overrides & {
		alternateIcons?: AlternateIcons;
		splash?: Splash;
		orientation?: Orientation;
		signing?: AndroidSigning;
		/** マニフェストに足す権限。例: `"android.permission.VIBRATE"`。 */
		usesPermissions?: readonly string[];
		/** マニフェストの meta-data。 */
		metaData?: Readonly<Record<string, string>>;
	};
	macos?: Overrides & {
		signing?: { identity?: string };
		permissions?: PermissionMessages;
		infoPlist?: InfoPlist;
	};
	windows?: Overrides & { signing?: { thumbprint?: string } };
	linux?: Overrides;
	web?: Overrides & {
		/** 配布版を置く URL のパス。省略時は `/`。サブフォルダーに置くなら `/app/` のように指定する。 */
		base?: string;
		/** 配布版の index.html の言語、説明、テーマの色。 */
		lang?: string;
		description?: string;
		themeColor?: string;
	};
	name?: string;
	version?: string;
	appId?: string;
	/** 配布版のアイコン。プロジェクトからの相対パスで指定する正方形の PNG (192 画素以上、1024 を推奨)。
	 * この 1 枚から、iOS、Android、macOS、Windows、Linux、Web のアイコンを作る。 */
	icon?: string;
	/**
	 * 最初に実行するファイル。プロジェクトからの相対パス。省略時は `src/App.tsx`。
	 * `render(App)` を呼ぶか、画面を返す関数を default export する。
	 */
	entry?: string;
	/** iOS と Android で、`System.setAppIcon(名前)` で切り替える別のアイコン。10 個まで。 */
	alternateIcons?: AlternateIcons;
	/** iOS と Android の配布版の起動画面。省略時はアイコンを中央に置く。 */
	splash?: {
		/** 中央に置く PNG。3 倍の解像度として扱う。 */
		image?: string;
		/** `#RRGGBB` の形の背景色。省略時は白。 */
		backgroundColor?: string;
	};
	platforms?: readonly Platform[];
	/**
	 * 同梱版を開けるリンクの接頭辞。例: `myapp://library`。アプリ専用の appId が必要。
	 * Router の `linkPrefixes` にも同じ値を指定する。
	 */
	links?: readonly string[];
	/**
	 * アプリに入れてよい設定の名前。`RUVO_PUBLIC_` で始まる名前だけを書ける。
	 * `import.meta.env.名前` で読む。値はアプリを持つ人なら読めるので、秘密の値は書かない。
	 */
	publicEnv?: readonly `RUVO_PUBLIC_${string}`[];
	/**
	 * 接頭辞のない既存の公開設定を個別に許可する。省略時は空。
	 * 値は配布物に入るため、機密情報を指定しない。新しい設定には publicEnv を使う。
	 */
	secretEnv?: readonly string[];
	/**
	 * 暗号化しない `http://` と `ws://` の通信を許す。省略時は false で、`https://` と `wss://` だけを使える。
	 * 内容は途中で読まれたり書き換えられたりするので、LAN の機器など、https を使えない相手がある場合だけ指定する。
	 */
	allowHttp?: boolean;
	/** 外部画像の取得と展開を配布版に含める。省略時は画像の参照から自動で判断する。 */
	remoteImages?: boolean;
	/** ストアに送る版の通し番号。提出のたびに増やす。省略時は 1。 */
	buildNumber?: number;
	/** 配布用の署名の指定。合言葉は書かず、環境変数で渡す。 */
	signing?: {
		android?: AndroidSigning;
		ios?: IosSigning;
		/** 指定すると、`ruvo build macos` がこの証明書で署名する。 */
		macos?: { identity?: string };
		/** 指定すると、`ruvo build windows` がこの証明書で署名する。拇印は 40 桁。 */
		windows?: { thumbprint?: string };
	};
	/** 権限は import した SDK から自動で決まるため、通常は指定しない。 */
	permissions?: {
		/** 概算の位置を使う。省略しても同じ。指定するときはアプリ専用の appId が必要。 */
		location?: "approximate";
		/** 許可の画面に出す説明を、iOS と macOS の配布版で置き換える。 */
		messages?: PermissionMessages;
	};
	/** `Widgets.update` で中身を送るウィジェット。`<WidgetElement>` で定義したものは書かない。 */
	widgets?: readonly {
		/** 英小文字で始まる英小文字、数字、ハイフン。`Widgets.update` に渡す。 */
		name: string;
		/** WidgetKit の種類。省略時は name。 */
		kind?: string;
		/** 追加する画面で利用者に見せる名前。 */
		title: string;
		/** 最初の大きさ。省略すると small。 */
		size?: "small" | "medium" | "large";
	}[];
	/**
	 * iOS と macOS の Info.plist に足す項目。自分で書いた Swift のコードが OS の許可を求めるときに、
	 * `NSMicrophoneUsageDescription` などの説明を書く。
	 */
	infoPlist?: InfoPlist;
	/**
	 * 自分で書いたネイティブコードが使う外部ライブラリ。書いたアプリだけが取得する。
	 */
	dependencies?: {
		/** Maven の座標。`"com.squareup.okhttp3:okhttp:4.12.0"` の形。Gradle が必要。 */
		android?: readonly string[];
		/** NuGet のパッケージ名と版。nuget.exe が必要。 */
		windows?: Readonly<Record<string, string>>;
	};
	development?: {
		hotReload?: boolean;
		preserveState?: boolean;
		openBrowser?: boolean;
	};
	build?: {
		optimize?: "debug" | "balanced" | "size" | "speed";
		treeShaking?: boolean;
		minify?: boolean;
	};
}

/** エディターで型補完を有効にする。CLI は構文木から引数を読み取る。 */
export function defineConfig(config: Config): Config {
	return config;
}
