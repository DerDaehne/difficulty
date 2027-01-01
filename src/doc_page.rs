//! `dif doc`: looks up a module, a type or a function of the standard library.

use std::process::ExitCode;

use dif::doc::{Found, Group, Page};

use crate::status_line;
use crate::term::{self, failure, Stream, Style, Text};

const INDENT: &str = "    ";

type Lines = Vec<(Style, String)>;

pub fn run(args: &[String], usage: impl Fn(&str) -> ExitCode) -> Result<ExitCode, ExitCode> {
    let lines = match args {
        [] => overview(&dif::doc::pages()),
        [option] if option.starts_with('-') => {
            return Err(usage(&format!("unknown option {option}")))
        }
        [name] => shown(&dif::doc::find(name).map_err(|message| {
            failure(&message);
            ExitCode::from(2)
        })?),
        _ => return Err(usage("doc takes one name")),
    };
    put(lines);
    Ok(ExitCode::SUCCESS)
}

/// `llms.txt` of this compiler, byte for byte.
pub fn reference() {
    write(include_bytes!("../llms.txt"));
}

fn put(lines: Lines) {
    let Some(look) = Stream::Out.look() else {
        let lines = lines.iter().map(|(_, line)| format!("{line}\n"));
        return write(lines.collect::<String>().as_bytes());
    };
    let mut text = Text::new(look);
    for (style, line) in lines {
        text.put(style, &line).end_line();
    }
    term::print(Stream::Out, text);
}

fn write(bytes: &[u8]) {
    use std::io::Write;
    // a reader that stops early (`| head`) is no error
    status_line::make_way(|| {
        let _ = std::io::stdout().write_all(bytes);
    });
}

fn plain(line: &str) -> (Style, String) {
    (Style::Plain, line.to_string())
}

fn strong(line: &str) -> (Style, String) {
    (Style::Strong, line.to_string())
}

fn overview(pages: &[Page]) -> Lines {
    let (modules, built_in): (Vec<&Page>, Vec<&Page>) = pages.iter().partition(|p| p.is_module);
    let mut lines = vec![strong("Built in")];
    lines.extend(built_in.into_iter().map(summary));
    lines.extend([plain(""), strong("Modules, each with `use std.<name>`")]);
    lines.extend(modules.into_iter().map(summary));
    lines.extend([
        plain(""),
        plain("dif doc json           all of a module or type"),
        plain("dif doc json.decode    one function, method or type"),
    ]);
    lines
}

fn summary(page: &Page) -> (Style, String) {
    let what = if page.name == "functions" {
        let mut names: Vec<&str> = page.entries().map(|e| e.name.as_str()).collect();
        names.dedup();
        names.join(" ")
    } else {
        first_sentence(&page.about.join(" ")).to_string()
    };
    plain(&format!("  {:<11}{what}", page.name))
}

fn first_sentence(text: &str) -> &str {
    let end = [". ", ": "].iter().filter_map(|stop| text.find(stop)).min();
    text[..end.unwrap_or(text.len())].trim_end_matches('.')
}

fn shown(found: &Found) -> Lines {
    let page = &found.page;
    let mut blocks: Vec<Lines> = Vec::new();
    if found.is_whole {
        let prefix = if page.is_module { "std." } else { "" };
        let mut head = vec![strong(&format!("{prefix}{}", page.name)), plain("")];
        head.extend(page.about.iter().map(|line| plain(line)));
        blocks.push(head);
        blocks.push(page.example.iter().map(|line| indented(line)).collect());
    }
    blocks.extend(page.groups.iter().map(group));
    blocks.retain(|block| !block.is_empty());
    blocks.join(&plain(""))
}

fn group(group: &Group) -> Lines {
    let signatures = group.entries.iter().flat_map(|e| e.signature.lines());
    let about = group.about.iter().map(|line| indented(line));
    signatures.map(strong).chain(about).collect()
}

fn indented(line: &str) -> (Style, String) {
    plain(format!("{INDENT}{line}").trim_end())
}
