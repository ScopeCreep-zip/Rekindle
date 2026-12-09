use super::*;

fn strs(src: &str) -> Vec<String> {
    tokens(src)
        .iter()
        .filter_map(|t| t.str().map(str::to_owned))
        .filter(|s| !s.is_empty())
        .collect()
}

#[test]
fn strings_templates_comments_and_regexes() {
    let src = "// \"no\"\nconst a = 'x\\'y'; /* [\"no\"] */ const r = /[\\w\"]+/g; const t = `a${f(\"in\")}b`;";
    assert_eq!(strs(src), ["x\\'y", "a\u{0}b", "in"]);
    let toks = tokens("a / b / c");
    assert_eq!(toks.iter().filter(|t| t.is('/')).count(), 2);
}

#[test]
fn brackets_match_across_strings() {
    let toks = tokens("[\"]\", [1, 2]] + x");
    assert_eq!(matching(&toks, 0, '[', ']'), Some(8));
    assert_eq!(matching(&toks, 3, '[', ']'), Some(7));
}
