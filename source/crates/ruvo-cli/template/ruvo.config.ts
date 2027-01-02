// App settings. Every item is optional.
import { defineConfig } from "ruvo/config";

export default defineConfig({
	name: "$title",
	version: "0.1.0",
	buildNumber: 1,
	// icon: "icon.png",

	// The first file to run. Without it, src/App.tsx is used.
	entry: "src/index.ts",

	// Values read from either list are bundled with the app. Never add secrets or tokens.
	// List public names starting with RUVO_PUBLIC_.
	publicEnv: [],
	// Only for existing public names without this prefix.
	secretEnv: [],

	// Use your own reversed domain in each app ID before publishing.
	// Configure signing per platform. Pass passwords through the build environment, outside both lists.
	ios: {
		appId: "com.ruvo.$id",
		// permissions: { camera: "..." },
		// infoPlist: { NSMicrophoneUsageDescription: "..." },
		// signing: { identity: "Apple Distribution: ...", provisioningProfile: "app.mobileprovision" },
	},
	android: {
		appId: "com.ruvo.$id",
		// orientation: "portrait",
		// signing: { keystore: "upload.jks", keyAlias: "upload" },
	},
	macos: {
		appId: "com.ruvo.$id",
		// permissions: { camera: "..." },
		// infoPlist: { NSMicrophoneUsageDescription: "..." },
		// signing: { identity: "Developer ID Application: ..." },
	},
	windows: {
		appId: "com.ruvo.$id",
		// signing: { thumbprint: "..." },
	},
	linux: {
		appId: "com.ruvo.$id",
	},
	web: {
		// description: "...",
	},
});
