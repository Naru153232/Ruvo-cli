// ruvo/testing。テストで使う端末機能の代役をまとめた入口。端末にもブラウザにも触れない。
// 個別の名前 (ruvo/camera-mock など) も同じ中身で使える。
export { createBiometricMock } from "ruvo/biometric-mock";
export { createCameraMock } from "ruvo/camera-mock";
export { createClipboardMock } from "ruvo/clipboard-mock";
export { createFilePickerMock } from "ruvo/file-picker-mock";
export { createLocationMock } from "ruvo/location-mock";
export { createNetworkMock } from "ruvo/network-mock";
export type { MockResponse } from "ruvo/network-mock";
export { createNotificationMock } from "ruvo/notification-mock";
export type { NotificationMock } from "ruvo/notification-mock";
export { createSecretMock } from "ruvo/secret-mock";
export { createShareMock } from "ruvo/share-mock";
