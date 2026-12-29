// yarn の Plug'n'Play が zip で持つパッケージを、Ruvo が読める node_modules に写す。
// `node -r .pnp.cjs` で実行し、引数はアプリの場所と、写した依存の内容を表す値。

const fs = require("node:fs");
const path = require("node:path");

const app = fs.realpathSync(process.argv[1]);
const pnp = require("pnpapi");
let workspace = false;

/** 実際の場所。peer 依存ごとの仮想の場所は、元の場所にする。 */
function real(location) {
	return path.resolve(pnp.resolveVirtual?.(location) ?? location);
}

/** パッケージの中身を写す。zip の中も読めるように、一つずつ読み書きする。 */
function copy(from, to) {
	fs.mkdirSync(to, { recursive: true });

	for (const name of fs.readdirSync(from)) {
		if (name === "node_modules" || name === ".git") {
			continue;
		}

		const source = path.join(from, name);
		const target = path.join(to, name);

		if (fs.statSync(source).isDirectory()) {
			copy(source, target);
		} else {
			fs.writeFileSync(target, fs.readFileSync(source));
		}
	}
}

/** 依存の名前と参照から、パッケージの情報を得る。入らなかった peer 依存は undefined。 */
function find(name, reference) {
	if (reference === null) {
		return undefined;
	}

	const locator = Array.isArray(reference) ? pnp.getLocator(reference[0], reference[1]) : pnp.getLocator(name, reference);

	return pnp.getPackageInformation(locator) ?? undefined;
}

const top = pnp.findPackageLocator(app + path.sep);

if (!top) {
	throw new Error(`${app} is not part of the yarn project. Run yarn install`);
}

const modules = path.join(app, "node_modules");
/** 置いた場所 (node_modules からの相対の段) と中身。 */
const placed = new Map();
const queue = [{ folder: app, information: pnp.getPackageInformation(top) }];

/** `folder` の中の import が、Node.js の探し方で見つける `name`。 */
function lookup(folder, name) {
	for (let current = folder; ; current = path.dirname(current)) {
		const found = placed.get(path.join(current, "node_modules", name));

		if (found !== undefined || current === app || current === path.dirname(current)) {
			return found;
		}
	}
}

for (let index = 0; index < queue.length; index += 1) {
	const { folder, information } = queue[index];

	for (const [name, reference] of information.packageDependencies) {
		const dependency = find(name, reference);

		// 一覧には自分自身も入っているので除く。
		if (!dependency || [app, real(information.packageLocation)].includes(real(dependency.packageLocation))) {
			continue;
		}

		const location = real(dependency.packageLocation);
		const found = lookup(folder, name);

		if (found === location) {
			continue;
		}

		// 同じ名前の別の版は、使うパッケージの中に置く。
		const target = path.join(found === undefined ? modules : path.join(folder, "node_modules"), name);
		workspace ||= dependency.linkType === "SOFT";

		fs.rmSync(target, { recursive: true, force: true });
		fs.mkdirSync(path.dirname(target), { recursive: true });

		copy(dependency.packageLocation, target);

		placed.set(target, location);
		queue.push({ folder: target, information: dependency });
	}
}

// ワークスペースのソースは `.pnp.cjs` を変えずに編集できるので、次の実行でも写し直す。
fs.mkdirSync(modules, { recursive: true });
fs.writeFileSync(path.join(modules, ".ruvo-pnp"), workspace ? `${process.argv[2]}+workspace` : process.argv[2]);
