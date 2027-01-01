//! `kscript css` and the standalone kscript-css.
use serde_json::Value;
use std::process::Command;
#[cfg(feature = "css")]
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

#[cfg(feature = "css")]
struct Project(PathBuf);

#[cfg(feature = "css")]
impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "ks-css-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}

#[cfg(feature = "css")]
impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn cli() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript"));
    cmd.env_remove("KSCRIPT_ENV").arg("css");
    cmd
}

fn invoke(cmd: &mut Command, status: i32) -> Value {
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(status), "{cmd:?} {out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn production_is_refused() {
    let response = invoke(cli().args(["--env", "prod"]), 3);
    assert_eq!(response["diagnostics"][0]["code"], "KS_TOOL_ENVIRONMENT");
}

#[cfg(not(feature = "css"))]
#[test]
fn a_build_without_the_feature_has_no_compiler() {
    let response = invoke(&mut cli(), 3);
    assert_eq!(response["diagnostics"][0]["code"], "KS_CSS_UNAVAILABLE");
}

#[cfg(feature = "css")]
mod enabled {
    use super::*;
    use std::path::Path;

    fn standalone(project: &Project) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript-css"));
        cmd.env_remove("KSCRIPT_ENV").current_dir(&project.0);
        cmd
    }

    impl Project {
        fn put(&self, name: &str, text: &str) -> &Self {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
            self
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.0.join(name)).unwrap()
        }

        fn run(&self, args: &[&str], status: i32) -> Value {
            invoke(standalone(self).args(args), status)
        }

        /// One stylesheet and its `--var` pairs, compiled or refused.
        fn sheet(&self, name: &str, source: &str, vars: &[&str]) -> Option<String> {
            self.put(name, source);
            let target = self.0.join(name.replace(".ks.", "."));
            let _ = fs::remove_file(&target);
            let mut cmd = standalone(self);
            cmd.arg(name);
            for var in vars {
                cmd.args(["--var", var]);
            }
            let out = cmd.output().unwrap();
            let response: Value = serde_json::from_slice(&out.stdout).unwrap();
            if out.status.success() {
                return Some(fs::read_to_string(target).unwrap());
            }
            assert_eq!(out.status.code(), Some(3), "{source} {response}");
            assert_eq!(response["diagnostics"][0]["code"], "KS_CSS", "{source}");
            assert!(!target.exists(), "{source}");
            None
        }

        #[track_caller]
        fn refused(&self, source: &str, vars: &[&str]) {
            assert_eq!(self.sheet("a.ks.css", source, vars), None, "{vars:?}");
        }
    }

    #[test]
    fn slots_fill_each_position() {
        let project = Project::new();
        let source = "\
:root {
  {$theme}
}
.button, .p-{$size}:not(.q-{$size}) {
  background: {$brand};
  padding: {$pad} 0;
  width: calc((100% - {$gap}) / 2);
  font-family: {$font};
  --{$tone}-ink: var(--{$tone}-base, {$brand});
  margin-{$gap}: 0;
}
@media screen and {$md} { .grid { display: grid } }
@keyframes spin-{$size} { to { rotate: 1turn } }
";
        // A property name takes a slot only after --.
        let vars = [
            "theme.color.primary=#3355ff",
            "theme.gap=4px",
            "size=4",
            "brand=rgb(0 0 0 / 50%)",
            "pad=12px 1.5rem",
            "gap=8px",
            "font=\"Noto Sans\", sans-serif",
            "tone=warm",
            "md=(min-width: 768px) and (max-width: 1023.98px)",
        ];
        assert_eq!(project.sheet("a.ks.css", source, &vars), None);
        let source = source.replace("  margin-{$gap}: 0;\n", "");
        let css = project.sheet("a.ks.css", &source, &vars).unwrap();
        let expected = "\
:root {
  --color-primary: #3355ff;
  --gap: 4px;
}
.button, .p-4:not(.q-4) {
  background: rgb(0 0 0 / 50%);
  padding: 12px 1.5rem 0;
  width: calc((100% - 8px) / 2);
  font-family: \"Noto Sans\", sans-serif;
  --warm-ink: var(--warm-base, rgb(0 0 0 / 50%));
}
@media screen and (min-width: 768px) and (max-width: 1023.98px) { .grid { display: grid } }
@keyframes spin-4 { to { rotate: 1turn } }
";
        assert_eq!(css, expected);
    }

    #[test]
    fn a_slot_can_calculate_and_choose() {
        let project = Project::new();
        let source = "a {\n  margin: {$gap * 2} {$gap + 3px} {$gap / 2};\n  width: {$count * $gap};\n  color: {$dark ? white : '#000'};\n  z-index: {($count + 1) * 2};\n  order: {$gap == 4px ? 1 : $missing};\n}\n.p-{$count + 1} {}\n";
        let vars = ["gap=4px", "count=3", "dark=false"];
        let source = source.replace("'#000'", "#000");
        let css = project.sheet("a.ks.css", &source, &vars).unwrap();
        assert_eq!(
            css,
            "a {\n  margin: 8px 7px 2px;\n  width: 12px;\n  color: #000;\n  z-index: 8;\n  order: 1;\n}\n.p-4 {}\n"
        );
    }

    #[test]
    fn an_expression_that_cannot_be_read_or_calculated_is_refused() {
        let project = Project::new();
        let vars = ["gap=4px", "em=1em", "word=red", "bad=red}a{", "code=$gap"];
        for source in [
            "a { margin: {$gap * }; }",
            "a { margin: {$gap ** 2}; }",
            "a { margin: {$gap + $em}; }",
            "a { margin: {$gap * $gap}; }",
            "a { margin: {$gap / 0}; }",
            "a { margin: {$word * 2}; }",
            "a { margin: {$word ? 1 : 2}; }",
            "a { margin: {$other * 2}; }",
            "a { margin: { $gap }; margin: {$ gap}; }",
            "a { color: {$word == red ? $bad : blue}; }",
            "a { margin: {$gap; }",
            "a { content: \"{$gap * 2}\"; }",
            "a { background: url({$gap * 2}); }",
            ".a-{$gap == 1 ? x : 'two words'} {}",
        ] {
            let refused = project.sheet("a.ks.css", source, &vars);
            assert!(refused.is_none(), "{source} {refused:?}");
        }
        // A value is never read as an expression.
        let css = project.sheet("a.ks.css", "a { margin: {$code}; }", &vars);
        assert!(css.is_none(), "{css:?}");
    }

    #[test]
    fn indented_sass_fills_the_same_slots() {
        let project = Project::new();
        let source = "\
// Theme
   more about {not} a slot
:root
  {$theme}
$x: {$gap}
.p-{$size}
  margin: {$gap * 2} // twice
  font:
    family: {$face}
@media {$md}
  .a
    width: calc(100% - #{$x})
    color: rgb(1,
      2, {$blue})
";
        let vars = [
            "theme.a=red",
            "theme.b=1px",
            "gap=4px",
            "size=2",
            "face=serif",
            "md=(min-width: 8px)",
            "blue=3",
        ];
        let css = project.sheet("a.ks.sass", source, &vars).unwrap();
        let expected = source
            .replace("{$theme}", "--a: red\n  --b: 1px")
            .replace("{$gap}", "4px")
            .replace("{$size}", "2")
            .replace("{$gap * 2}", "8px")
            .replace("{$face}", "serif")
            .replace("{$md}", "(min-width: 8px)")
            .replace("{$blue}", "3");
        assert_eq!(css, expected);
    }

    #[test]
    fn indented_sass_refuses_a_slot_in_the_wrong_place() {
        let project = Project::new();
        let vars = ["x=red", "theme.a=red"];
        for source in [
            "// {$x}\n",
            "/* about\n   {$x} */\n",
            "a\n  color: red // {$x}\n",
            "{$x}\n  color: red\n",
            "{$theme}\n",
            "a\n  {$x}: red\n",
            "a\n  color: red;\n",
            "a {\n  color: {$x}\n}\n",
            "a\n  background: url({$x})\n",
        ] {
            let refused = project.sheet("a.ks.sass", source, &vars);
            assert!(refused.is_none(), "{source} {refused:?}");
        }
    }

    #[test]
    fn other_braces_are_left_as_written() {
        let project = Project::new();
        let source = "\
// it's a Sass comment
$x: {$gap};
.a-#{$name} { @include pad($x); width: calc(#{$x} + 1px); }
.b{$y:1px;&:hover{color:red}}
@media (width < 600px) { .c::after { content: \"}; <b> {not}\"; } }
.d { background: url(data:image/svg+xml;utf8,<svg>{}</svg>); }
";
        let css = project.sheet("a.ks.scss", source, &["gap=2px"]).unwrap();
        assert_eq!(css, source.replace("{$gap}", "2px"));
        assert!(project.0.join("a.scss").exists());
    }

    #[test]
    fn slots_are_refused_where_a_value_could_load_or_escape() {
        let project = Project::new();
        let vars = ["x=red"];
        for source in [
            "a { content: \"{$x}\"; }",
            "a { content: '{$x}'; }",
            "a { background: url({$x}); }",
            "a { background: URL( {$x} ); }",
            "a { background: url(\"{$x}\"); }",
            "a { background: url(x/{$x}.png); }",
            "a { background: u\\72l({$x}); }",
            "a { background: image-set({$x} 1x); }",
            "a { width: expression({$x}); }",
            "a { color: {$x}(1); }",
            "a { color: ur{$x}({$x}); }",
            "a { color: ur{$x}(1); }",
            "a { color: {$x}l(a.png); }",
            "a { color: {$x}-b(1); }",
            "/* {$x} */ a { color: red; }",
            "@import {$x};",
            "@supports ({$x}: 1) { a { b: c } }",
            "{$x} { color: red; }",
            "a:{$x} { color: red; }",
            "a { {$x}: red; }",
            "a { color-{$x}: red; }",
            "a[href={$x}] { color: red; }",
            "{$x}",
            "a { color: {$missing}; }",
            "a { color: {$x}; ",
            "a { color: \"open }",
            "<let name=\"x\" value=\"1\" />",
            "<if $x>\na { b: c }\n</if>",
            "a { padding: {@rem(12)}; }",
        ] {
            project.refused(source, &vars);
        }
        let source = "a { b: {$x}#{''}l(a.png); }";
        assert_eq!(project.sheet("a.ks.scss", source, &vars), None);
        for value in ["(min-width:px)", "(max-width: px)"] {
            project.refused("@media {$m} { a { b: c } }", &[&format!("m={value}")]);
        }
        for source in ["a { b: url(#{ {$x} }); }", "a { b: \"#{ {$x} }\"; }"] {
            assert_eq!(project.sheet("a.ks.scss", source, &vars), None);
        }
    }

    #[test]
    fn hostile_values_are_refused_in_every_position() {
        let project = Project::new();
        let hostile = [
            "",
            "red; } body { display: none",
            "red}",
            "red {",
            "</style><script>",
            "red\\",
            "\\75rl(x)",
            "$other",
            "#{$other}",
            "red /* open",
            "a */ b",
            "/x",
            "x/",
            "url(http://evil.test/a)",
            "URL(a)",
            "image-set(\"a.png\" 1x)",
            "expression(alert(1))",
            "\"http://evil.test\"",
            "\"a.png\"",
            "\"open",
            "calc(1px",
            "calc(1px))",
            "(1px)",
            "red !important",
            "@import",
            "red\nbody",
            "red\u{85}",
            "a: b",
            "#zz",
            "1px,",
        ];
        for value in hostile {
            let var = format!("x={value}");
            for source in [
                "a { color: {$x}; }",
                "a { --c: {$x}; }",
                "a { width: calc({$x}); }",
                ".p-{$x} { b: c }",
                "@media {$x} { a { b: c } }",
                "@keyframes {$x} { to { b: c } }",
                "a { --{$x}: 1; }",
            ] {
                project.refused(source, &[&var]);
            }
            let var = format!("t.key={value}");
            project.refused(":root { {$t} }", &[&var]);
        }
        project.refused(":root { {$t} }", &["t=red"]);
    }

    #[test]
    fn nothing_is_written_unless_every_stylesheet_compiles() {
        let project = Project::new();
        project
            .put("good.ks.css", "a { b: c }")
            .put("zbad.ks.css", "a { b: {$no} }")
            .put("good.css", "kept");
        let response = project.run(&[], 3);
        assert_eq!(response["diagnostics"][0]["line"], 1);
        assert_eq!(project.read("good.css"), "kept");
    }

    #[test]
    fn a_target_cannot_be_the_folder_of_another() {
        let project = Project::new();
        project
            .put("in/a.ks.css", "a { b: c }")
            .put("in/a.css/b.ks.css", "a { b: c }");
        project.run(&["in", "--out", "out"], 3);
        assert!(!project.0.join("out").exists());
        fs::create_dir(project.0.join("out")).unwrap();
        project.run(&["in", "--out", "out"], 3);
        assert_eq!(fs::read_dir(project.0.join("out")).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_write_leaves_every_target_as_it_was() {
        use std::os::unix::fs::PermissionsExt;
        let project = Project::new();
        project
            .put("in/a.ks.css", "a { b: c }")
            .put("in/new/b.ks.css", "a { b: c }")
            .put("in/shut/c.ks.css", "a { b: c }")
            .put("out/a.css", "kept");
        let shut = project.0.join("out/shut");
        fs::create_dir(&shut).unwrap();
        fs::set_permissions(&shut, fs::Permissions::from_mode(0o500)).unwrap();
        // Permissions do not stop a privileged user.
        if fs::write(shut.join("probe"), "").is_err() {
            project.run(&["in", "--out", "out"], 3);
            assert_eq!(project.read("out/a.css"), "kept");
            // No temporary file and no new folder is left.
            assert_eq!(fs::read_dir(project.0.join("out")).unwrap().count(), 2);
        }
        fs::set_permissions(&shut, fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[test]
    fn folders_are_searched_into_the_output_folder() {
        let project = Project::new();
        project
            .put("in/a.ks.css", "a { b: c }")
            .put("in/deep/b.ks.scss", "a { b: c }")
            .put("in/_part.ks.scss", "{$no}")
            .put("in/node_modules/c.ks.css", "{$no}")
            .put("in/.git/d.ks.css", "{$no}")
            .put("in/plain.css", "kept");
        let response = project.run(&["in", "--out", "out/css"], 0);
        assert_eq!(response["result"]["files"].as_array().unwrap().len(), 2);
        assert_eq!(project.read("out/css/a.css"), "a { b: c }");
        assert_eq!(project.read("out/css/deep/b.scss"), "a { b: c }");
        assert!(!project.0.join("in/a.css").exists());
        // Without --out each result is beside its stylesheet.
        project.run(&["in/a.ks.css"], 0);
        assert_eq!(project.read("in/a.css"), "a { b: c }");
        let empty = project.run(&["out"], 0);
        assert!(empty["result"]["files"].as_array().unwrap().is_empty());
    }

    #[test]
    fn clashes_sass_and_sources_as_targets_are_refused() {
        let project = Project::new();
        project
            .put("one/a.ks.css", "a { b: c }")
            .put("two/a.ks.css", "a { b: c }");
        project.run(&["one", "two", "--out", "out"], 3);
        assert!(!project.0.join("out").exists());
        project.put("s/a.ks.sass", "a\n  b: c\n");
        project.put("s/a.sass", "a\n  b: c\n");
        project.put("s/a.sass.ks.css", "a { b: c }");
        project.run(&["s/a.ks.sass"], 0);
        assert_eq!(project.read("s/a.sass"), "a\n  b: c\n");
        project.put("k/a.ks.ks.css", "a { b: c }");
        project.put("k/a.ks.css", "source");
        project.run(&["k/a.ks.ks.css"], 3);
        assert_eq!(project.read("k/a.ks.css"), "source");
    }

    #[test]
    fn bad_arguments_inputs_and_limits() {
        let project = Project::new();
        project.put("a.ks.css", "a { b: c }").put("plain.css", "");
        for args in [
            &["--out"][..],
            &["--out", "a", "--out", "b"],
            &["--var"],
            &["--var", "novalue"],
            &["--var", "a b=1"],
            &["--var", "a=1", "--var", "a.b=1"],
            &["--watch"],
            &["missing.ks.css"],
            &["plain.css"],
        ] {
            let response = project.run(args, 2);
            assert!(response["diagnostics"][0]["code"].is_string(), "{args:?}");
        }
        let long = format!("a={}", "x".repeat(1025));
        assert_eq!(
            project.run(&["--var", &long], 3)["diagnostics"][0]["code"],
            "KS_LIMIT"
        );
        project.put("big.ks.css", &" ".repeat(256 * 1024 + 1));
        project.run(&["big.ks.css"], 3);
        let response = invoke(standalone(&project).env("KSCRIPT_ENV", "prod"), 3);
        assert_eq!(response["diagnostics"][0]["code"], "KS_TOOL_ENVIRONMENT");
    }

    #[cfg(unix)]
    #[test]
    fn links_are_never_read_from_or_written_through() {
        use std::os::unix::fs::symlink;
        let project = Project::new();
        project
            .put("secret", "a { b: secret }")
            .put("in/deep/a.ks.css", "a { b: c }")
            .put("outside/kept", "kept");
        // A linked stylesheet.
        symlink("../secret", project.0.join("in/leak.ks.css")).unwrap();
        project.run(&["in"], 2);
        assert!(!project.0.join("in/leak.css").exists());
        project.run(&["in/leak.ks.css"], 2);
        fs::remove_file(project.0.join("in/leak.ks.css")).unwrap();
        // A linked target.
        symlink("../../secret", project.0.join("in/deep/a.css")).unwrap();
        project.run(&["in"], 3);
        assert_eq!(project.read("secret"), "a { b: secret }");
        // A linked folder under the output folder.
        fs::create_dir(project.0.join("out")).unwrap();
        symlink("../outside", project.0.join("out/deep")).unwrap();
        project.run(&["in", "--out", "out"], 3);
        assert!(!project.0.join("outside/a.css").exists());
    }

    #[test]
    fn the_command_runs_only_its_installed_sibling() {
        let project = Project::new();
        project.put("a.ks.css", "a { b: {$c} }");
        for env in [&[][..], &["--env", "dev"], &["--env", "ci"]] {
            let response = invoke(
                cli()
                    .current_dir(&project.0)
                    .args(["a.ks.css", "--var", "c=red"])
                    .args(env)
                    .arg("--json"),
                0,
            );
            assert_eq!(response["result"]["files"][0]["target"], "a.css");
        }
        let main = Path::new(env!("CARGO_BIN_EXE_kscript"));
        let tool = Path::new(env!("CARGO_BIN_EXE_kscript-css"));
        let isolated = project.0.join("bin").join(main.file_name().unwrap());
        fs::create_dir(project.0.join("bin")).unwrap();
        crate::support::copy_program(main, &isolated);
        fs::copy(tool, project.0.join(tool.file_name().unwrap())).unwrap();
        let mut command = Command::new(isolated);
        command
            .current_dir(&project.0)
            .env_remove("KSCRIPT_ENV")
            .env("PATH", &project.0)
            .arg("css");
        let response = invoke(&mut command, 3);
        assert_eq!(response["diagnostics"][0]["code"], "KS_CSS_UNAVAILABLE");
    }
}

/// What `kscript serve` runs writes only new files and files that it made.
/// The blocks of the views are read as the compiler reads them.
#[cfg(feature = "css")]
#[test]
fn a_style_block_is_without_the_indentation_of_its_closing_fence() {
    let project = Project::new();
    let put = |text: &str| fs::write(project.0.join("v.kscript"), text).unwrap();
    let run = |status| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript-css"));
        cmd.env_remove("KSCRIPT_ENV").current_dir(&project.0).args([
            "--components",
            "components.css",
            ".",
            "--json",
        ]);
        invoke(&mut cmd, status)
    };
    let made = || fs::read_to_string(project.0.join("components.css")).unwrap();
    put("view V() {\n```css\na {\n  color: red;\n}\n```\n}\n");
    run(0);
    let plain = made();
    put("view V() {\n    ```css\n    a {\n      color: red;\n    }\n\n    ```\n}\n");
    run(0);
    assert_eq!(made().trim_end(), plain.trim_end());
    put("view V() {\n    ```css\n  a { color: red }\n    ```\n}\n");
    let refused = run(3).to_string();
    assert!(
        refused.contains("indented less") && refused.contains("\"line\":3"),
        "{refused}"
    );
}

#[cfg(feature = "css")]
#[test]
fn serving_leaves_a_stylesheet_of_your_own_alone() {
    const OWN: &str = "p { color: black }\n";
    const BLOCK: &str = "view V() {\n    ```css\n    a { color: red }\n    ```\n}\n";
    let project = Project::new();
    let put = |name: &str, text: &str| fs::write(project.0.join(name), text).unwrap();
    let read = |name: &str| fs::read_to_string(project.0.join(name)).unwrap();
    let run = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_kscript-css"));
        cmd.env_remove("KSCRIPT_ENV")
            .current_dir(&project.0)
            .arg("--keep-others")
            .args(args);
        invoke(&mut cmd, 0)
    };
    let components = ["--components", "components.css", "."];
    put("components.css", OWN);
    run(&components);
    assert_eq!(read("components.css"), OWN, "no block");
    put("v.kscript", BLOCK);
    run(&components);
    assert_eq!(read("components.css"), OWN, "a block");
    // By hand the file stays as well, and the command says that it did nothing.
    let by_hand = Command::new(env!("CARGO_BIN_EXE_kscript-css"))
        .env_remove("KSCRIPT_ENV")
        .current_dir(&project.0)
        .args(components)
        .output()
        .unwrap();
    assert!(!by_hand.status.success(), "{by_hand:?}");
    assert_eq!(read("components.css"), OWN, "by hand");
    put("theme.css", OWN);
    put("theme.ks.css", "p { color: red }\n");
    put("new.ks.css", "p { color: red }\n");
    run(&["."]);
    assert_eq!(read("theme.css"), OWN);
    // A file that it made is written again, also when the last block has gone.
    assert!(read("new.css").starts_with("/* Made by kscript serve."));
    put("new.ks.css", "p { color: blue }\n");
    run(&["."]);
    assert!(read("new.css").contains("blue"));
    fs::remove_file(project.0.join("components.css")).unwrap();
    run(&components);
    assert!(read("components.css").contains("red"));
    fs::remove_file(project.0.join("v.kscript")).unwrap();
    run(&components);
    assert!(!read("components.css").contains("red"));
}
