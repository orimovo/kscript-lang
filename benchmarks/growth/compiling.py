"""Programs of size n for `kscript check`. Checking one must stay in proportion to its size."""


def lines(n, line):
    return "\n".join(line.replace("#", str(i)) for i in range(n)) + "\n"


def joined(n, item, separator=", "):
    return separator.join(item.replace("#", str(i)) for i in range(n))


CASES = {
    "check.statements": lambda n: "var t = 0\n" + lines(n, "t += #") + "echo t\n",
    "check.bindings": lambda n: lines(n, "let v# = #") + "echo v0\n",
    "check.allowed": lambda n: lines(n, "// kscript: allow KS_UNUSED\nlet v# = #"),
    "check.reassigned": lambda n: "var xs = []\n" + lines(n, "xs = xs->push(#)") + "echo xs\n",
    "check.functions": lambda n: lines(n, "fn f#(x: int): int => x + #") + "echo f0(1)\n",
    "check.calls": lambda n: "fn f(x: int): int => x + 1\nvar t = 0\n" + lines(n, "t += f(#)"),
    "check.call chain": lambda n: "fn f0(x: int): int => x\n" + "".join(
        f"fn f{i}(x: int): int => f{i - 1}(x)\n" for i in range(1, n)) + "echo f0(1)\n",
    "check.structs": lambda n: lines(n, "struct S# { id: int, name: string }"),
    "check.fields": lambda n: "struct S {\n" + lines(n, "f#: int") + "}\n",
    "check.constants": lambda n: lines(n, "const C# = #") + "echo C0\n",
    "check.enum": lambda n: f"enum E {{ {joined(n, 'v#')} }}\necho E.v0\n",
    "check.match": lambda n: "fn f(x: int): int => match x {\n" + lines(n, "# => #")
                             + "any => 0\n}\necho f(1)\n",
    "check.enum match": lambda n: f"enum E {{ {joined(n, 'v#')} }}\nfn f(x: E): int => match x {{\n"
                                  + lines(n, "E.v# => #") + "}\necho f(E.v0)\n",
    "check.else if": lambda n: "let x = 1\nif x == 0 { echo 0 }"
                               + "".join(f" else if x == {i} {{ echo {i} }}" for i in range(1, n)),
    "check.list literal": lambda n: f"let xs = [{joined(n, '#')}]\necho xs.length\n",
    "check.map literal": lambda n: f"let m = {{{joined(n, 'k#: #')}}}\necho m.length\n",
    "check.rows literal": lambda n: "struct Row { id: int, name: string }\nlet xs: list<Row> = ["
                                    + joined(n, "{id: #, name: 'n'}") + "]\necho xs.length\n",
    "check.interpolation": lambda n: "let x = 1\n" + lines(n, 'echo "a{x}b{x}"'),
    "check.long text": lambda n: "echo '" + "ab c " * n + "'\n",
    "check.comments": lambda n: lines(n, "// line #") + "echo 1\n",
    "check.closures": lambda n: "let k = 1\n" + lines(n, "let f# = fn(x: int) => x + k + #"),
    "check.expressions": lambda n: "let x = 1\n" + lines(n, "echo x + # * 2 - x"),
    "check.nullable": lambda n: "fn f(x: int?): int {\nvar t = 0\n"
                                + lines(n, "if x != null => t += x") + "return t\n}\necho f(1)\n",
}

# Within the limits on one declaration (256 members) and on local functions.
SIZES = {"check.fields": 60, "check.enum": 60, "check.enum match": 60, "check.closures": 40}


def write(folder, case, size):
    path = folder / f"{case.replace('.', '-').replace(' ', '-')}-{size}" / "main.kscript"
    path.parent.mkdir()
    path.write_text(CASES[case](size), encoding="utf-8")
    return path
