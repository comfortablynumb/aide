//! More languages coloured without a grammar, in the form of `langs.rs`:
//! kept apart and written compactly to stay readable.

use crate::langs::{Lang, BASE, HASH, MARKUP};

#[rustfmt::skip]
pub(crate) const MORE: &[Lang] = &[
    Lang {
        name: "vue",
        extensions: &["vue"],
        ..MARKUP
    },
    Lang {
        name: "svelte",
        extensions: &["svelte"],
        ..MARKUP
    },
    Lang {
        name: "dart",
        extensions: &["dart"],
        keywords: &[
            "abstract", "as", "assert", "async", "await", "base", "break", "case", "catch", "class", "const", "continue", "covariant", "default",
            "deferred", "do", "dynamic", "else", "enum", "export", "extends", "extension", "external", "factory", "final", "finally", "for", "get",
            "hide", "if", "implements", "import", "in", "interface", "is", "late", "library", "mixin", "new", "of", "on", "operator", "part",
            "required", "rethrow", "return", "sealed", "set", "show", "static", "super", "switch", "sync", "this", "throw", "try", "typedef", "var",
            "void", "when", "while", "with", "yield",
        ],
        types: &[
            "int", "double", "num", "bool", "String", "List", "Map", "Set", "Object", "Future", "Stream", "Iterable", "Function", "Never", "Null",
        ],
        at_names: true,
        ..BASE
    },
    Lang {
        name: "scala",
        extensions: &["scala", "sc", "sbt"],
        keywords: &[
            "abstract", "case", "catch", "class", "def", "derives", "do", "else", "end", "enum", "export", "extends", "extension", "final", "finally",
            "for", "given", "if", "implicit", "import", "lazy", "match", "new", "object", "opaque", "open", "override", "package", "private",
            "protected", "return", "sealed", "super", "then", "this", "throw", "trait", "try", "type", "using", "val", "var", "while", "with",
            "yield",
        ],
        types: &[
            "Int", "Long", "Double", "Float", "Boolean", "String", "Unit", "Any", "AnyRef", "Nothing", "Char", "Byte", "Short", "Option", "List",
            "Map", "Set", "Seq", "Vector", "Array", "Future",
        ],
        at_names: true,
        ..BASE
    },
    Lang {
        name: "fsharp",
        extensions: &["fs", "fsx", "fsi"],
        block: Some(("(*", "*)")),
        keywords: &[
            "abstract", "and", "as", "assert", "base", "begin", "class", "default", "delegate", "do", "done", "downcast", "downto", "elif", "else",
            "end", "exception", "extern", "finally", "fixed", "for", "fun", "function", "global", "if", "in", "inherit", "inline", "interface",
            "internal", "lazy", "let", "match", "member", "module", "mutable", "namespace", "new", "not", "of", "open", "or", "override", "private",
            "public", "rec", "return", "select", "sig", "static", "struct", "then", "to", "try", "type", "upcast", "use", "val", "void", "when",
            "while", "with", "yield",
        ],
        types: &["int", "float", "bool", "string", "char", "unit", "list", "array", "option", "seq", "decimal", "byte", "int64"],
        ..BASE
    },
    Lang {
        name: "solidity",
        extensions: &["sol"],
        keywords: &[
            "abstract", "as", "assembly", "break", "calldata", "catch", "constant", "constructor", "continue", "contract", "delete", "do", "else",
            "emit", "enum", "error", "event", "external", "fallback", "for", "function", "if", "immutable", "import", "indexed", "interface",
            "internal", "is", "library", "mapping", "memory", "modifier", "new", "override", "payable", "pragma", "private", "public", "pure",
            "receive", "return", "returns", "revert", "storage", "struct", "throw", "try", "type", "unchecked", "using", "view", "virtual", "while",
        ],
        types: &["address", "bool", "string", "bytes", "bytes32", "uint", "uint8", "uint256", "int", "int256"],
        ..BASE
    },
    Lang {
        name: "d",
        extensions: &["d", "di"],
        keywords: &[
            "abstract", "alias", "align", "asm", "assert", "auto", "body", "break", "case", "cast", "catch", "class", "const", "continue", "debug",
            "default", "delegate", "deprecated", "do", "else", "enum", "export", "extern", "final", "finally", "for", "foreach", "foreach_reverse",
            "function", "goto", "if", "immutable", "import", "in", "inout", "interface", "invariant", "is", "lazy", "mixin", "module", "new",
            "nothrow", "out", "override", "package", "pragma", "private", "protected", "public", "pure", "ref", "return", "scope", "shared", "static",
            "struct", "super", "switch", "synchronized", "template", "this", "throw", "try", "typeid", "typeof", "union", "unittest", "version",
            "while", "with",
        ],
        types: &[
            "bool", "byte", "ubyte", "short", "ushort", "int", "uint", "long", "ulong", "float", "double", "real", "char", "wchar", "dchar", "void",
            "string", "size_t",
        ],
        at_names: true,
        ..BASE
    },
    Lang {
        name: "shader",
        extensions: &["glsl", "vert", "frag", "comp", "geom", "hlsl", "wgsl"],
        keywords: &[
            "attribute", "const", "uniform", "varying", "buffer", "shared", "layout", "in", "out", "inout", "struct", "if", "else", "for", "while",
            "do", "switch", "case", "default", "break", "continue", "return", "discard", "precision", "highp", "mediump", "lowp", "fn", "let", "var",
            "cbuffer", "register",
        ],
        types: &[
            "void", "bool", "int", "uint", "float", "double", "half", "vec2", "vec3", "vec4", "ivec2", "ivec3", "ivec4", "mat2", "mat3", "mat4",
            "float2", "float3", "float4", "float4x4", "sampler2D", "samplerCube", "f32", "i32", "u32",
        ],
        at_names: true,
        ..BASE
    },
    Lang {
        name: "verilog",
        extensions: &["v", "vh", "sv", "svh"],
        keywords: &[
            "module", "endmodule", "input", "output", "inout", "assign", "always", "always_ff", "always_comb", "always_latch", "begin", "end", "if",
            "else", "case", "casez", "endcase", "for", "generate", "endgenerate", "parameter", "localparam", "posedge", "negedge", "initial",
            "function", "endfunction", "task", "endtask", "interface", "endinterface", "modport", "package", "endpackage", "import", "typedef",
            "enum", "struct", "packed", "return",
        ],
        types: &["wire", "reg", "logic", "integer", "bit", "byte", "real", "time", "int", "shortint", "longint", "signed", "unsigned", "string"],
        ..BASE
    },
    Lang {
        name: "gleam",
        extensions: &["gleam"],
        block: None,
        keywords: &["as", "assert", "case", "const", "echo", "fn", "if", "import", "let", "opaque", "panic", "pub", "test", "todo", "type", "use"],
        types: &["Int", "Float", "String", "Bool", "List", "Nil", "Result", "Option", "Dict"],
        constants: &["True", "False", "Nil", "Ok", "Error"],
        at_names: true,
        ..BASE
    },
    Lang {
        name: "r",
        extensions: &["r"],
        files: &[".rprofile"],
        keywords: &["if", "else", "repeat", "while", "function", "for", "in", "next", "break", "return", "library", "require", "source"],
        constants: &["TRUE", "FALSE", "NULL", "NA", "NaN", "Inf"],
        ..HASH
    },
    Lang {
        name: "julia",
        extensions: &["jl"],
        block: Some(("#=", "=#")),
        keywords: &[
            "abstract", "baremodule", "begin", "break", "catch", "const", "continue", "do", "else", "elseif", "end", "export", "finally", "for",
            "function", "global", "if", "import", "in", "isa", "let", "local", "macro", "module", "mutable", "primitive", "quote", "return", "struct",
            "try", "type", "using", "where", "while",
        ],
        types: &[
            "Int", "Int32", "Int64", "Float32", "Float64", "Bool", "String", "Char", "Symbol", "Vector", "Matrix", "Array", "Dict", "Set", "Tuple",
            "Any",
        ],
        constants: &["true", "false", "nothing", "missing"],
        at_names: true,
        ..HASH
    },
    Lang {
        name: "elixir",
        extensions: &["ex", "exs", "heex"],
        keywords: &[
            "after", "alias", "and", "case", "catch", "cond", "def", "defdelegate", "defexception", "defguard", "defimpl", "defmacro", "defmacrop",
            "defmodule", "defoverridable", "defp", "defprotocol", "defstruct", "do", "else", "end", "fn", "for", "if", "import", "in", "not", "or",
            "quote", "raise", "receive", "require", "rescue", "super", "throw", "try", "unless", "unquote", "use", "when", "with",
        ],
        constants: &["true", "false", "nil"],
        at_names: true,
        ..HASH
    },
    Lang {
        name: "crystal",
        extensions: &["cr"],
        keywords: &[
            "abstract", "alias", "annotation", "as", "asm", "begin", "break", "case", "class", "def", "do", "else", "elsif", "end", "ensure", "enum",
            "extend", "for", "fun", "if", "in", "include", "lib", "loop", "macro", "module", "next", "of", "out", "pointerof", "private", "protected",
            "require", "rescue", "return", "select", "self", "sizeof", "struct", "super", "then", "type", "typeof", "uninitialized", "union",
            "unless", "until", "verbatim", "when", "while", "with", "yield",
        ],
        types: &["Int32", "Int64", "Float64", "Bool", "String", "Char", "Symbol", "Array", "Hash"],
        constants: &["true", "false", "nil"],
        ..HASH
    },
    Lang {
        name: "nim",
        extensions: &["nim", "nims", "nimble"],
        block: Some(("#[", "]#")),
        keywords: &[
            "addr", "and", "as", "asm", "bind", "block", "break", "case", "cast", "concept", "const", "continue", "converter", "defer", "discard",
            "distinct", "div", "do", "elif", "else", "end", "enum", "except", "export", "finally", "for", "from", "func", "if", "import", "in",
            "include", "interface", "is", "isnot", "iterator", "let", "macro", "method", "mixin", "mod", "not", "notin", "object", "of", "or", "out",
            "proc", "ptr", "raise", "ref", "return", "shl", "shr", "static", "template", "try", "tuple", "type", "using", "var", "when", "while",
            "xor", "yield",
        ],
        types: &["int", "int32", "int64", "float", "float64", "bool", "string", "char", "seq", "array", "set", "cstring", "byte"],
        constants: &["true", "false", "nil"],
        ..HASH
    },
    Lang {
        name: "gdscript",
        extensions: &["gd"],
        keywords: &[
            "and", "as", "assert", "await", "break", "breakpoint", "class", "class_name", "const", "continue", "elif", "else", "enum", "extends",
            "for", "func", "if", "in", "is", "match", "not", "or", "pass", "preload", "return", "self", "signal", "static", "super", "var", "void",
            "while", "yield",
        ],
        types: &["int", "float", "bool", "String", "Array", "Dictionary", "Vector2", "Vector3", "Node"],
        constants: &["true", "false", "null", "PI", "TAU"],
        at_names: true,
        ..HASH
    },
    Lang {
        name: "perl",
        extensions: &["pl", "pm"],
        keywords: &[
            "my", "our", "local", "sub", "package", "use", "no", "require", "if", "elsif", "else", "unless", "while", "until", "for", "foreach", "do",
            "last", "next", "redo", "return", "eval", "die", "warn", "print", "printf", "say", "and", "or", "not", "xor", "eq", "ne", "lt", "gt",
            "le", "ge", "cmp", "qw", "defined", "ref", "bless", "shift", "push", "pop", "scalar", "keys", "values", "each", "delete", "exists",
        ],
        constants: &["undef"],
        dollar: true,
        ..HASH
    },
    Lang {
        name: "tcl",
        extensions: &["tcl"],
        keywords: &[
            "proc", "set", "if", "else", "elseif", "while", "for", "foreach", "return", "switch", "expr", "puts", "global", "upvar", "uplevel",
            "namespace", "package", "source", "catch", "error", "break", "continue", "incr", "list", "lindex", "lappend", "string",
        ],
        constants: &["true", "false"],
        dollar: true,
        ..HASH
    },
    Lang {
        name: "awk",
        extensions: &["awk"],
        keywords: &[
            "BEGIN", "END", "function", "if", "else", "while", "for", "do", "break", "continue", "next", "exit", "return", "print", "printf",
            "getline", "delete", "in",
        ],
        constants: &[],
        dollar: true,
        ..HASH
    },
    Lang {
        name: "nix",
        extensions: &["nix"],
        block: Some(("/*", "*/")),
        keywords: &["assert", "else", "if", "in", "inherit", "let", "or", "rec", "then", "with"],
        ..HASH
    },
    Lang {
        name: "haskell",
        extensions: &["hs", "lhs"],
        line_comments: &["--"],
        block: Some(("{-", "-}")),
        quotes: "\"",
        keywords: &[
            "case", "class", "data", "default", "deriving", "do", "else", "family", "forall", "foreign", "if", "import", "in", "infix", "infixl",
            "infixr", "instance", "let", "module", "newtype", "of", "qualified", "then", "type", "where",
        ],
        types: &["Int", "Integer", "Float", "Double", "Char", "String", "Bool", "Maybe", "Either", "IO"],
        constants: &["True", "False", "Nothing"],
        ..BASE
    },
    Lang {
        name: "elm",
        extensions: &["elm"],
        line_comments: &["--"],
        block: Some(("{-", "-}")),
        keywords: &["alias", "as", "case", "else", "exposing", "if", "import", "in", "let", "module", "of", "port", "then", "type", "where"],
        types: &["Int", "Float", "Bool", "String", "Char", "List", "Maybe", "Result", "Html", "Cmd", "Sub"],
        constants: &["True", "False", "Nothing"],
        ..BASE
    },
    Lang {
        name: "ocaml",
        extensions: &["ml", "mli", "mll", "mly"],
        line_comments: &[],
        block: Some(("(*", "*)")),
        quotes: "\"",
        keywords: &[
            "and", "as", "assert", "begin", "class", "constraint", "do", "done", "downto", "else", "end", "exception", "external", "for", "fun",
            "function", "functor", "if", "in", "include", "inherit", "initializer", "lazy", "let", "match", "method", "module", "mutable", "new",
            "nonrec", "object", "of", "open", "or", "private", "rec", "sig", "struct", "then", "to", "try", "type", "val", "virtual", "when", "while",
            "with",
        ],
        types: &["int", "float", "bool", "string", "char", "unit", "list", "array", "option", "ref", "bytes"],
        constants: &["true", "false"],
        ..BASE
    },
    Lang {
        name: "erlang",
        extensions: &["erl", "hrl"],
        line_comments: &["%"],
        block: None,
        keywords: &[
            "after", "and", "andalso", "band", "begin", "bnot", "bor", "bsl", "bsr", "bxor", "case", "catch", "cond", "div", "end", "fun", "if",
            "let", "not", "of", "or", "orelse", "receive", "rem", "try", "when", "xor", "maybe",
        ],
        constants: &["true", "false", "undefined", "ok", "error"],
        ..BASE
    },
    Lang {
        name: "clojure",
        extensions: &["clj", "cljs", "cljc", "edn"],
        line_comments: &[";"],
        block: None,
        quotes: "\"",
        keywords: &[
            "def", "defn", "defmacro", "defmulti", "defmethod", "defprotocol", "defrecord", "deftype", "defonce", "fn", "let", "letfn", "loop",
            "recur", "if", "when", "cond", "condp", "case", "do", "doseq", "dotimes", "for", "ns", "require", "import", "use", "try", "catch",
            "finally", "throw", "and", "or", "not",
        ],
        constants: &["true", "false", "nil"],
        ..BASE
    },
    Lang {
        name: "lisp",
        extensions: &["lisp", "lsp", "el", "scm", "ss", "rkt"],
        line_comments: &[";"],
        block: Some(("#|", "|#")),
        quotes: "\"",
        keywords: &[
            "defun", "defvar", "defparameter", "defmacro", "define", "lambda", "let", "if", "cond", "case", "when", "unless", "loop", "do", "dolist",
            "dotimes", "progn", "begin", "setq", "setf", "quote", "and", "or", "not", "provide", "require", "module",
        ],
        constants: &["t", "nil"],
        ..BASE
    },
    Lang {
        name: "fortran",
        extensions: &["f", "for", "f90", "f95", "f03", "f08"],
        line_comments: &["!"],
        block: None,
        keywords: &[
            "program", "end", "module", "use", "implicit", "none", "dimension", "allocatable", "intent", "in", "out", "inout", "subroutine",
            "function", "call", "contains", "if", "then", "else", "elseif", "endif", "do", "enddo", "while", "select", "case", "return", "stop",
            "print", "write", "read", "open", "close", "allocate", "deallocate", "type", "class", "procedure", "public", "private", "interface",
            "result", "pure", "elemental", "recursive", "parameter",
        ],
        types: &["integer", "real", "complex", "logical", "character"],
        constants: &[],
        ignore_case: true,
        ..BASE
    },
    Lang {
        name: "vhdl",
        extensions: &["vhd", "vhdl"],
        line_comments: &["--"],
        block: None,
        quotes: "\"",
        keywords: &[
            "architecture", "begin", "component", "constant", "downto", "else", "elsif", "end", "entity", "for", "function", "generic", "if", "in",
            "is", "library", "loop", "map", "of", "out", "port", "process", "range", "report", "return", "select", "signal", "then", "to", "type",
            "use", "variable", "wait", "when", "while", "with", "and", "or", "not", "xor", "nand", "nor",
        ],
        types: &["bit", "bit_vector", "std_logic", "std_logic_vector", "integer", "natural", "boolean", "string", "unsigned", "signed"],
        constants: &["true", "false"],
        ignore_case: true,
        ..BASE
    },
    Lang {
        name: "pascal",
        extensions: &["pas", "pp", "dpr"],
        block: Some(("{", "}")),
        quotes: "'",
        keywords: &[
            "and", "array", "as", "asm", "begin", "case", "class", "const", "constructor", "destructor", "div", "do", "downto", "else", "end",
            "except", "exports", "file", "finalization", "finally", "for", "function", "goto", "if", "implementation", "in", "inherited",
            "initialization", "inline", "interface", "is", "label", "library", "mod", "not", "object", "of", "or", "out", "packed", "procedure",
            "program", "property", "raise", "record", "repeat", "set", "shl", "shr", "then", "threadvar", "to", "try", "type", "unit", "until",
            "uses", "var", "while", "with", "xor",
        ],
        types: &["integer", "boolean", "char", "string", "real", "double", "byte", "word", "longint", "cardinal"],
        constants: &["true", "false", "nil"],
        ignore_case: true,
        ..BASE
    },
    Lang {
        name: "vb",
        extensions: &["vb", "vbs"],
        line_comments: &["'"],
        block: None,
        quotes: "\"",
        keywords: &[
            "and", "as", "async", "await", "byref", "byval", "case", "catch", "class", "const", "dim", "do", "each", "else", "elseif", "end", "enum",
            "exit", "finally", "for", "friend", "function", "get", "handles", "if", "implements", "imports", "in", "inherits", "interface", "is",
            "loop", "me", "mod", "module", "mustinherit", "mustoverride", "mybase", "namespace", "new", "next", "not", "of", "or", "orelse",
            "overridable", "overrides", "private", "property", "protected", "public", "raiseevent", "readonly", "return", "select", "set", "shared",
            "structure", "sub", "then", "throw", "to", "try", "until", "using", "when", "while", "withevents",
        ],
        types: &["boolean", "integer", "long", "double", "single", "string", "object", "date", "decimal", "byte", "char"],
        constants: &["true", "false", "nothing"],
        ignore_case: true,
        ..BASE
    },
];
