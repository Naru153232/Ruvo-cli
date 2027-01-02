// 渡した名前のパッケージの最新版を並行して調べ、JSON で出す。1つでも分からなければ失敗にする。
// 版の一覧全体は大きいので、最新版の情報だけを取得する。
const registry = (process.env.npm_config_registry || "https://registry.npmjs.org/").replace(/\/?$/, "/");

Promise.all(
	process.argv.slice(1).map(async (name) => {
		const response = await fetch(`${registry}${name.replace("/", "%2f")}/latest`, { signal: AbortSignal.timeout(15000) });

		if (!response.ok) {
			throw new Error(name);
		}

		return [name, (await response.json()).version];
	}),
).then(
	(versions) => console.log(JSON.stringify(Object.fromEntries(versions))),
	() => process.exit(1),
);
