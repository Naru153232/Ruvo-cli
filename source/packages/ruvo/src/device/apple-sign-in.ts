// Apple でサインイン (iOS)。結果の identityToken は、アプリのサーバーで検証してから使う。
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps } from "ruvo/jsx-runtime";
import { callNative, nativeAvailable, nativeView, promptNative } from "ruvo/native";
import { DeviceError } from "ruvo/operation";
import type { DeviceErrorCode, DeviceTask } from "ruvo/operation";

/** 初回のサインインだけで受け取れる項目。 */
export type AppleSignInScope = "email" | "fullName";

export type AppleSignInOptions = {
	scopes?: AppleSignInScope[];
	/** サーバーが作った、一度だけ使う値。identityToken にそのまま入る。 */
	nonce?: string;
};

export type AppleCredential = {
	/** この開発者のアプリの中で変わらない、利用者の ID。 */
	user: string;
	/** 署名付きの JWT。サーバーで署名、宛先、期限、nonce を確かめる。 */
	identityToken: string | null;
	/** サーバーがトークンに交換する、短い時間だけ使える値。 */
	authorizationCode: string | null;
	/** 初回だけ届く。 */
	email: string | null;
	/** 初回だけ届く。 */
	fullName: { givenName: string | null; familyName: string | null } | null;
};

/** 前にサインインした利用者の今の状態。 */
export type AppleCredentialState = "authorized" | "revoked" | "notFound" | "transferred";

export type AppleSignInButtonProps = Omit<ElementProps["view"], "children" | "onPress" | "onError">
	& AppleSignInOptions & {
	/** 文字の種類。省略すると `"signIn"`。 */
	type?: "signIn" | "continue" | "signUp";
	/** 見た目。省略すると `"auto"` で、OS の配色に合わせて黒か白になる。 */
	variant?: "auto" | "black" | "white" | "outline";
	/** 角の丸み。省略すると OS の標準。 */
	radius?: number;
	disabled?: boolean;
	onSignIn?: (credential: AppleCredential) => void;
	/** 失敗したとき。利用者がやめたときの `code` は `cancelled`。 */
	onError?: (error: DeviceError) => void;
	/** この部品を使えない環境で表示するもの。 */
	fallback?: Child;
};

const SystemButton = nativeView("appleSignIn", ["signIn", "error"]);

/** Apple でサインインを使えるか。`ruvo build ios` で作ったアプリだけで true になる。 */
export function isAppleSignInAvailable(): boolean {
	return nativeAvailable("appleSignIn");
}

/** 依頼の値を、ホストに渡す形にそろえる。 */
function request(options: AppleSignInOptions): { scopes: string[]; nonce: string | null } {
	return {
		scopes: (options.scopes ?? []).filter((scope) => scope === "email" || scope === "fullName"),
		nonce: options.nonce ?? null,
	};
}

/** OS のサインインの画面を開く。押下の処理の中で、最初の await より前に呼ぶ。 */
export function signInWithApple(options: AppleSignInOptions = {}): DeviceTask<AppleCredential> {
	return promptNative("appleSignIn", "signIn", request(options));
}

/** 保存した利用者の状態を調べる。OS が照会に失敗したら DeviceError("io") で拒否し、再試行できる。 */
export function appleCredentialState(user: string): DeviceTask<AppleCredentialState> {
	return callNative("appleSignIn", "state", { user });
}

/** Apple の標準のボタン。押すとそのままサインインの画面を開く。 */
export const AppleSignInButton: Component<AppleSignInButtonProps> = (props) => {
	const {
		scopes, nonce, type = "signIn", variant = "auto", radius, disabled = false, onSignIn, onError,
		fallback, class: given, className, ...rest
	} = props;

	if (!isAppleSignInAvailable()) {
		return fallback === undefined ? null : jsx("view", { ...rest, children: fallback });
	}

	return jsx("view", {
		...rest,
		class: ["ruvo-apple-sign-in", className ?? given].filter(Boolean).join(" "),
		children: jsx(SystemButton, {
			style: { flex: 1, alignSelf: "stretch" },
			...request({ scopes, nonce }),
			type,
			variant,
			radius: radius ?? null,
			disabled,
			onSignIn,
			onError: (code: DeviceErrorCode) => onError?.(new DeviceError(code)),
		}),
	});
};
