// NODE_PATH=…/node_modules node editors/check/textmate.js
// Needs vscode-textmate and vscode-oniguruma. Compares the scopes of the grammar with
// editors/sample/expected.tsv, and the indentation rules of VS Code with the short forms of the
// sample.
const fs = require("fs");
const path = require("path");
const textmate = require("vscode-textmate");
const oniguruma = require("vscode-oniguruma");

const root = path.dirname(__dirname);
const read = (file) => fs.readFileSync(path.join(root, file), "utf8");

// The first prefix that fits the innermost scope with a class wins.
const CLASSES = [
	["comment", "comment"],
	["constant.character.escape", "escape"],
	["punctuation.section.interpolation", "interpolation"],
	["meta.embedded", "plain"],
	["string", "string"],
	["constant.numeric", "number"],
	["constant", "constant"],
	["keyword.operator", "operator"],
	["keyword", "keyword"],
	["storage", "keyword"],
	["variable.language", "keyword"],
	["support.type", "type"],
	["support.function", "builtin"],
	["entity.name.type", "type"],
	["entity.name.function", "function"],
	["entity.name.namespace", "module"],
	["variable.other.enummember", "variant"],
	["variable.other.property", "field"],
	["variable.parameter", "parameter"],
];

function classOf(scopes) {
	for (const scope of [...scopes].reverse()) {
		const found = CLASSES.find(([prefix]) => scope === prefix || scope.startsWith(prefix + "."));
		if (found) return found[1];
	}
	return "plain";
}

async function loadGrammar() {
	const wasm = fs.readFileSync(require.resolve("vscode-oniguruma/release/onig.wasm"));
	await oniguruma.loadWASM(wasm.buffer.slice(wasm.byteOffset, wasm.byteOffset + wasm.byteLength));
	const registry = new textmate.Registry({
		onigLib: Promise.resolve({
			createOnigScanner: (patterns) => new oniguruma.OnigScanner(patterns),
			createOnigString: (text) => new oniguruma.OnigString(text),
		}),
		loadGrammar: async () =>
			textmate.parseRawGrammar(read("vscode/syntaxes/dif.tmLanguage.json"), "dif.json"),
	});
	return registry.loadGrammar("source.dif");
}

function tokenize(grammar, lines) {
	let state = textmate.INITIAL;
	return lines.map((line) => {
		const result = grammar.tokenizeLine(line, state);
		state = result.ruleStack;
		return result.tokens;
	});
}

// VS Code takes the line before, adds a tab if it matches the one pattern and takes one away
// if the line itself matches the other. Lines that go on a statement are beyond these rules, so
// only the part of the sample without them is compared.
function checkIndentation(lines) {
	const rules = JSON.parse(read("vscode/language-configuration.json")).indentationRules;
	const increase = new RegExp(rules.increaseIndentPattern);
	const decrease = new RegExp(rules.decreaseIndentPattern);
	const tabs = (line) => line.length - line.replace(/^\t+/, "").length;
	const marker = lines.findIndex((line) => line.startsWith("// The short forms"));
	const code = lines.slice(marker + 1).filter((line) => line.trim() !== "");
	const differing = code.slice(1).filter((line, i) => {
		const want = tabs(code[i]) + increase.test(code[i]) - decrease.test(line);
		return Math.max(want, 0) !== tabs(line);
	});
	differing.forEach((line) => console.log(`indented otherwise by VS Code: ${line}`));
	console.log(`textmate: ${code.length - 1} lines indented, ${differing.length} differ`);
	return marker >= 0 && code.length > 1 && differing.length === 0;
}

async function main() {
	const lines = read("sample/main.dif").split("\n");
	const tokens = tokenize(await loadGrammar(), lines);
	let checked = 0;
	let wrong = 0;
	for (const row of read("sample/expected.tsv").split("\n").filter(Boolean)) {
		const [line, expected, snippet] = row.split("\t");
		const [, before, token, after] = snippet.match(/^(.*?)⟦(.*?)⟧(.*)$/);
		const start = lines[line - 1].indexOf(before + token + after);
		const first = start + before.length;
		for (const column of start < 0 ? [-1] : [first, first + token.length - 1]) {
			const at = start < 0 ? null : tokens[line - 1].find((t) => t.startIndex <= column && column < t.endIndex);
			const got = at ? classOf(at.scopes) : "(text not found)";
			checked += 1;
			if (got !== expected) {
				wrong += 1;
				console.log(`line ${line} ${snippet}: expected ${expected}, got ${got}`);
			}
		}
	}
	console.log(`textmate: ${checked} positions checked, ${wrong} wrong`);
	const indented = checkIndentation(lines);
	process.exitCode = checked > 0 && wrong === 0 && indented ? 0 : 1;
}

main();
