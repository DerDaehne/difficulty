//! The error examples that the tests of `dif fix` run through.

use std::path::Path;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

/// The sources of all error examples: the `dif error` blocks of the spec and tests/err.
pub fn error_sources() -> Vec<(String, String)> {
    let mut v = Vec::new();
    let spec = std::fs::read_to_string(Path::new(ROOT).join("docs/spec.md")).unwrap();
    let lines: Vec<&str> = spec.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        i += 1;
        if !l.starts_with("```dif error") {
            continue;
        }
        let start = i;
        while lines[i] != "```" {
            i += 1;
        }
        v.push((
            format!("spec line {start}"),
            lines[start..i].join("\n") + "\n",
        ));
    }
    let mut files: Vec<_> = std::fs::read_dir(Path::new(ROOT).join("tests/err"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    for f in files {
        v.push((
            f.display().to_string(),
            std::fs::read_to_string(&f).unwrap(),
        ));
    }
    // fixes the examples above do not reach: no spec example shows them
    for src in [
        "void main() {\n\tint x\u{200B} = 1\n}\n",
        "void main() {\n\tprint(\"a\");\n}\n",
        "?int f(str s) {\n\treturn try -s.parse_int()\n}\n\nvoid main() {\n\tprint(f(\"3\"))\n}\n",
        "void main() {\n\tprint(\"a}\")\n}\n",
        "void main() {\n\tprint(0X1F)\n}\n",
        "void main() {\n\tif true {\n\t\tprint(1)\n\t}\n\telse {\n\t\tprint(2)\n\t}\n}\n",
        "void show(int n) {\n\tprint(n)\n}\n\nvoid main() {\n\tint x = 0\n\tshow(mut x)\n}\n",
        "void main() {\n\tint n = 3\n\tif n = 3 {\n\t\tprint(n)\n\t}\n}\n",
        "struct Point {\n\tint x\n}\n\nvoid main() {\n\tPoint p = Point{x: 0}\n\tif p == Point{x: 0} {\n\t\tprint(p.x)\n\t}\n}\n",
    ] {
        v.push(("inline".to_string(), src.to_string()));
    }
    v
}
