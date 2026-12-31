// node editors/check/tree-sitter.js [path of dif]
// Needs the tree-sitter CLI and a built compiler (default: target/debug/dif). Checks that
// the committed parser is the one grammar.js describes, that the trees of the test corpus
// are right, and that every program of the repository `dif check` accepts parses.
const fs = require("fs");
const os = require("os");
const path = require("path");
const { spawnSync } = require("child_process");

const repository = path.dirname(path.dirname(__dirname));
const grammar = path.join(repository, "editors/tree-sitter-dif");
const compiler = path.resolve(process.argv[2] ?? path.join(repository, "target/debug/dif"));
const scratch = fs.mkdtempSync(path.join(os.tmpdir(), "tree-sitter-dif-"));

const DOCUMENTS = ["docs/spec.md", "llms.txt", "README.md", "README.de.md"];

function run(command, args, cwd = grammar) {
	const result = spawnSync(command, args, { cwd, encoding: "utf8", maxBuffer: 1 << 28 });
	if (result.error) throw result.error;
	return { ok: result.status === 0, text: result.stdout + result.stderr };
}

function report(ok, message) {
	console.log(`tree-sitter: ${message}`);
	if (!ok) process.exitCode = 1;
}

function filesBelow(folder) {
	return fs
		.readdirSync(folder, { recursive: true, withFileTypes: true })
		.filter((entry) => entry.isFile())
		.map((entry) => path.relative(folder, path.join(entry.parentPath, entry.name)))
		.sort();
}

function checkGenerated() {
	const fresh = path.join(scratch, "generated");
	const generated = run("tree-sitter", ["generate", "--abi", "14", "--output", fresh]);
	if (!generated.ok) return report(false, `generate failed\n${generated.text}`);
	const read = (folder, file) => fs.readFileSync(path.join(folder, file), "utf8");
	const committed = path.join(grammar, "src");
	const files = filesBelow(fresh);
	const stale = files.filter(
		(file) =>
			!fs.existsSync(path.join(committed, file)) || read(fresh, file) !== read(committed, file),
	);
	const ok = files.length > 0 && stale.length === 0;
	report(ok, `${files.length} generated files compared, ${stale.length} stale ${stale.join(" ")}`);
}

function checkCorpus() {
	const result = run("tree-sitter", ["test"]);
	const total = result.text.match(/Total parses: (\d+); successful parses: (\d+)/);
	const ok = result.ok && total !== null && Number(total[1]) > 0;
	report(ok, ok ? `corpus: ${total[2]} of ${total[1]} trees right` : result.text);
}

// The ```dif blocks of a document as programs; those that show an error are left out, and
// `file` blocks lie next to the program that follows them.
function documentPrograms(document) {
	const text = fs.readFileSync(path.join(repository, document), "utf8");
	const programs = [];
	let folder = null;
	for (const [, kind, body] of text.matchAll(/^```dif *(.*)\n([^]*?)^```$/gm)) {
		if (kind.startsWith("error")) continue;
		folder ??= path.join(scratch, path.basename(document), String(programs.length));
		const name = kind.startsWith("file ") ? kind.slice("file ".length) : "main.dif";
		const file = path.join(folder, name);
		const statements = /^(snippet|panic)/.test(kind);
		fs.mkdirSync(path.dirname(file), { recursive: true });
		fs.writeFileSync(file, statements ? `void main() {\n${body}}\n` : body);
		programs.push(file);
		if (name === "main.dif") folder = null;
	}
	return programs;
}

function repositoryPrograms() {
	return run("git", ["ls-files", "*.dif"], repository)
		.text.split("\n")
		.filter(Boolean)
		.map((file) => path.join(repository, file));
}

function checkPrograms() {
	const documented = DOCUMENTS.map(documentPrograms);
	const candidates = [...repositoryPrograms(), ...documented.flat()];
	const valid = candidates.filter((file) => run(compiler, ["check", file]).ok);
	// a `file` block may hold the mistake that the example behind it shows
	const programs = documented.flat().filter((file) => path.basename(file) === "main.dif");
	const refused = programs.filter((file) => !valid.includes(file));
	report(
		documented.every((found) => found.length > 0) && refused.length === 0,
		`${programs.length} programs in documents, ${refused.length} not accepted by dif check`,
	);
	// a file is listed if its tree holds an ERROR or a MISSING node
	const list = path.join(scratch, "valid.txt");
	fs.writeFileSync(list, valid.join("\n") + "\n");
	const parsed = run("tree-sitter", ["parse", "--quiet", "--paths", list]);
	const broken = parsed.text.split("\n").filter((line) => /\((ERROR|MISSING)/.test(line));
	report(
		parsed.ok && valid.length > 0,
		`${valid.length} valid programs parsed, ${broken.length} with ERROR or MISSING`,
	);
	if (!parsed.ok) console.log(parsed.text);
}

try {
	checkGenerated();
	checkCorpus();
	checkPrograms();
} finally {
	fs.rmSync(scratch, { recursive: true });
}
