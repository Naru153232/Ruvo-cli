/**
 * `/demo/button` のようにパスで直接開いた URL を、画面の指定 `#/demo/button` にそろえる。
 */

/** index.html の `<base>` より深いパスで開かれ、`#` がなければ書き換える。 */
export function openPath() {
	const root = new URL(".", document.baseURI).pathname;
	const { pathname, search, hash } = location;

	if (hash || !pathname.startsWith(root)) {
		return;
	}

	const path = pathname.slice(root.length).replace(/\/+$/, "");

	if (path && !path.endsWith(".html")) {
		history.replaceState(history.state, "", `${root}${search}#/${path}`);
	}
}
