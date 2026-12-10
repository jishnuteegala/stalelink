use std::{
    fs,
    path::{Path, PathBuf},
};

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::{Expr, ExprCall, ExprMethodCall, Macro, visit::Visit};

#[derive(Debug)]
struct TimingCall {
    name: String,
    line: usize,
    column: usize,
}

impl TimingCall {
    fn new(ident: &syn::Ident) -> Self {
        let start = ident.span().start();
        Self {
            name: ident.to_string(),
            line: start.line,
            column: start.column + 1,
        }
    }
}

#[derive(Default)]
struct TimingVisitor {
    calls: Vec<TimingCall>,
}

impl TimingVisitor {
    fn record_timing_call(&mut self, ident: &syn::Ident) {
        if ident == "sleep" || ident == "set_delay" {
            self.calls.push(TimingCall::new(ident));
        }
    }
}

fn scan_macro_tokens(tokens: &TokenStream, calls: &mut Vec<TimingCall>) {
    let tokens = tokens.clone().into_iter().collect::<Vec<_>>();
    let mut index = 0;
    while index < tokens.len() {
        if let TokenTree::Ident(ident) = &tokens[index] {
            let is_stringify = ident == "stringify"
                && matches!(tokens.get(index + 1), Some(TokenTree::Punct(punct)) if punct.as_char() == '!')
                && matches!(tokens.get(index + 2), Some(TokenTree::Group(_)));
            if is_stringify {
                index += 3;
                continue;
            }
            let is_call = matches!(
                tokens.get(index + 1),
                Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis
            );
            if is_call && (ident == "sleep" || ident == "set_delay") {
                calls.push(TimingCall::new(ident));
            }
        } else if let TokenTree::Group(group) = &tokens[index] {
            scan_macro_tokens(&group.stream(), calls);
        }
        index += 1;
    }
}

impl<'ast> Visit<'ast> for TimingVisitor {
    fn visit_macro(&mut self, node: &'ast Macro) {
        if node
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "stringify")
        {
            return;
        }
        scan_macro_tokens(&node.tokens, &mut self.calls);
        syn::visit::visit_macro(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        if let Expr::Path(path) = &*node.func
            && let Some(segment) = path.path.segments.last()
        {
            self.record_timing_call(&segment.ident);
        }
        syn::visit::visit_expr_call(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        self.record_timing_call(&node.method);
        syn::visit::visit_expr_method_call(self, node);
    }
}

fn timing_calls(source: &str) -> Vec<TimingCall> {
    let file = syn::parse_file(source).unwrap();
    let mut visitor = TimingVisitor::default();
    visitor.visit_file(&file);
    visitor.calls
}

fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

#[test]
fn timing_detector_catches_multiline_calls_and_bound_durations() {
    let calls = timing_calls(
        r#"
fn bad() {
    let wait = Duration::from_millis(100);
    std::thread::sleep(
        wait,
    );
    ResponseTemplate::new(200).set_delay(
        wait,
    );
}
"#,
    );
    let names = calls
        .iter()
        .map(|call| call.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["sleep", "set_delay"]);
}

#[test]
fn timing_detector_catches_calls_inside_macro_bodies() {
    let calls = timing_calls(
        r#"
fn bad() {
    let wait = Duration::from_millis(100);
    tokio::select! {
        _ = tokio::time::sleep(wait) => {}
        _ = std::future::ready(()) => {}
    }
    tokio::join!(
        ResponseTemplate::new(200).set_delay(wait),
        std::future::ready(()),
    );
    tokio::select! {
        _ = async {
            let text = "tokio::time::sleep(wait)";
            text.len()
        } => {}
    }
}
"#,
    );
    let names = calls
        .iter()
        .map(|call| call.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["sleep", "set_delay"]);
    assert_eq!((calls[0].line, calls[0].column), (5, 26));
}

#[test]
fn timing_detector_ignores_stringify_inputs() {
    let calls = timing_calls(
        r#"
fn ok() {
    let label = stringify!(tokio::time::sleep(wait));
    assert!(label.contains("sleep"));
    assert_eq!(
        stringify!(ResponseTemplate::new(200).set_delay(wait)),
        "ResponseTemplate::new(200).set_delay(wait)",
    );
}
"#,
    );
    assert!(calls.is_empty());
}

#[test]
fn timing_detector_ignores_comments_and_string_literals() {
    let calls = timing_calls(
        r#"
fn ok() {
    // std::thread::sleep(Duration::from_millis(100));
    let text = "ResponseTemplate::new(200).set_delay(wait)";
    assert!(text.contains("delay"));
}
"#,
    );
    assert!(calls.is_empty());
}

#[test]
fn integration_tests_do_not_use_fixed_waits() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let crates = root.join("crates");
    let mut files = Vec::new();
    for entry in fs::read_dir(crates).unwrap() {
        let tests = entry.unwrap().path().join("tests");
        if tests.is_dir() {
            rust_files(&tests, &mut files);
        }
    }

    let mut offenders = Vec::new();
    for file in files {
        for call in timing_calls(&fs::read_to_string(&file).unwrap()) {
            offenders.push(format!(
                "{}:{}:{}: {}",
                file.strip_prefix(&root).unwrap().display(),
                call.line,
                call.column,
                call.name
            ));
        }
    }

    assert!(
        offenders.is_empty(),
        "fixed waits and delayed mock responses make integration tests flaky; use a rendezvous, channel, barrier, explicit server control, or tokio::time::advance with a paused clock instead\n{}",
        offenders.join("\n")
    );
}
