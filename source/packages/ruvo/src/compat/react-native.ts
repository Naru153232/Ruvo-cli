// ruvo/react-native。npm の部品が `react-native` から読む名前の窓口。React Native の実装は含まない。
// 名前ごとに分けたモジュールは、compiler が使うものだけを読み込む。
export { StyleSheet } from "ruvo/rn-style";
export {
	Platform,
	Dimensions,
	useWindowDimensions,
	PixelRatio,
	Appearance,
	useColorScheme,
	AppState,
	Keyboard,
	I18nManager,
	InteractionManager,
	LogBox,
	NativeModules,
	TurboModuleRegistry,
	unstable_batchedUpdates,
} from "ruvo/rn-api";
export {
	View,
	Text,
	TextInput,
	Image,
	ImageBackground,
	Pressable,
	TouchableOpacity,
	TouchableHighlight,
	TouchableWithoutFeedback,
	TouchableNativeFeedback,
	Button,
	SafeAreaView,
	KeyboardAvoidingView,
	PanResponder,
} from "ruvo/rn-components";
export { Switch, ActivityIndicator, StatusBar } from "ruvo/rn-controls";
export { ScrollView, RefreshControl } from "ruvo/rn-scroll";
export { FlatList, SectionList } from "ruvo/rn-lists";
export { Modal, Alert, FeedbackHost } from "ruvo/rn-dialogs";
export { Linking, Share } from "ruvo/rn-device";
export { Animated, Easing, useAnimatedValue } from "ruvo/rn-animated";

// 型だけの名前。変換の結果には残らない。
export type { ImageStyle, StyleProp, TextStyle, ViewStyle } from "ruvo/rn-style";
export type { ImageProps, PressableProps, TextInputProps, TextProps, ViewProps } from "ruvo/rn-components";
export type { ScrollViewProps } from "ruvo/rn-scroll";
export type { FlatListProps, SectionListProps } from "ruvo/rn-lists";

export type ColorSchemeName = "light" | "dark" | null | undefined;
export type AppStateStatus = "active" | "background" | "inactive";
export type NativeSyntheticEvent<T> = { nativeEvent: T };
export type LayoutChangeEvent = NativeSyntheticEvent<{
	layout: { x: number; y: number; width: number; height: number };
}>;
export type NativeScrollEvent = { contentOffset: { x: number; y: number } };
export type GestureResponderEvent = any;
