use anyhow::Result;

use reformat_api::formatter::{FormatConfig, Formatter};
use reformat_api::ExecutionMode;

#[cfg(feature = "export-plugin")]
use reformat_api::formatter::config_from_options;
#[cfg(feature = "export-plugin")]
use reformat_api::formatter::Language;
#[cfg(feature = "export-plugin")]
use reformat_api::{
    FormatOutput, LanguageDescriptor, PLUGIN_API_VERSION, PluginError,
    PluginMetadata, PluginRequest, PluginResponse,
};
use reformat_plugin_ecma as ecma;

pub struct TypeScriptFormatter;

impl Formatter for TypeScriptFormatter {
    fn format(&self, source: &str, config: &FormatConfig) -> Result<String> {
        ecma::format_source(
            source,
            config,
            &tree_sitter_typescript::LANGUAGE_TSX.into(),
            ExecutionMode::Strict,
        )
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use reformat_api::formatter::{FormatConfig, IndentStyle};

    fn fmt(input: &str) -> String {
        let f = TypeScriptFormatter;
        let config = FormatConfig::default();
        f.format(input, &config).unwrap()
    }

    fn fmt_with(config: FormatConfig, input: &str) -> String {
        let f = TypeScriptFormatter;
        f.format(input, &config).unwrap()
    }

    fn ts_config(options: &[(&str, &str)]) -> FormatConfig {
        let mut config = FormatConfig::default();
        for (key, value) in options {
            config.set_language_option(*key, *value);
        }
        config
    }

    // --- Variable with type annotation ---

    #[test]
    fn test_typed_const() {
        assert_eq!(fmt("const x:number=1;"), "const x: number = 1;\n");
    }

    #[test]
    fn test_typed_let_no_init() {
        assert_eq!(fmt("let name:string;"), "let name: string;\n");
    }

    // --- Function with type annotations ---

    #[test]
    fn test_typed_function() {
        assert_eq!(
            fmt("function add(a:number,b:number):number{return a+b}"),
            "function add(a: number, b: number): number {\n  return a + b;\n}\n"
        );
    }

    #[test]
    fn test_function_type_parameters() {
        assert_eq!(
            fmt("function identity<T>(x:T):T{return x}"),
            "function identity<T>(x: T): T {\n  return x;\n}\n"
        );
    }

    // --- Interface ---

    #[test]
    fn test_interface() {
        let input = "interface User{name:string;age:number}";
        let expected = "interface User {\n  name: string;\n  age: number;\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_interface_extends() {
        let input = "interface Admin extends User{role:string}";
        let expected = "interface Admin extends User {\n  role: string;\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_interface_empty() {
        assert_eq!(fmt("interface Empty{}"), "interface Empty {}\n");
    }

    // --- Type alias ---

    #[test]
    fn test_type_alias_simple() {
        assert_eq!(fmt("type ID=string;"), "type ID = string;\n");
    }

    #[test]
    fn test_type_alias_union() {
        assert_eq!(
            fmt("type Result=Success|Failure;"),
            "type Result = Success | Failure;\n"
        );
    }

    // --- Enum ---

    #[test]
    fn test_enum() {
        let input = "enum Color{Red,Green,Blue}";
        let expected = "enum Color {\n  Red,\n  Green,\n  Blue,\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_enum_with_values() {
        let input = "enum Status{Active=1,Inactive=0}";
        let expected = "enum Status {\n  Active = 1,\n  Inactive = 0,\n}\n";
        assert_eq!(fmt(input), expected);
    }

    #[test]
    fn test_const_enum() {
        let input = "const enum Dir{Up,Down}";
        let expected = "const enum Dir {\n  Up,\n  Down,\n}\n";
        assert_eq!(fmt(input), expected);
    }

    // --- Abstract class ---

    #[test]
    fn test_abstract_class() {
        let input = "abstract class Shape{abstract area():number}";
        let expected = "abstract class Shape {\n  abstract area(): number;\n}\n";
        assert_eq!(fmt(input), expected);
    }

    // --- As expression ---

    #[test]
    fn test_as_expression() {
        assert_eq!(
            fmt("const x=value as string;"),
            "const x = value as string;\n"
        );
    }

    // --- Non-null assertion ---

    #[test]
    fn test_non_null_assertion() {
        assert_eq!(fmt("const x=value!;"), "const x = value!;\n");
    }

    // --- Satisfies expression ---

    #[test]
    fn test_satisfies_expression() {
        assert_eq!(
            fmt("const x=value satisfies Type;"),
            "const x = value satisfies Type;\n"
        );
    }

    // --- Generic call ---

    #[test]
    fn test_generic_call() {
        assert_eq!(
            fmt("const x=foo<number>(1);"),
            "const x = foo<number>(1);\n"
        );
    }

    // --- Arrow function with return type ---

    #[test]
    fn test_arrow_return_type() {
        assert_eq!(
            fmt("const f=(x:number):number=>x+1;"),
            "const f = (x: number): number => x + 1;\n"
        );
    }

    // --- Class with type parameters ---

    #[test]
    fn test_class_generic() {
        let input = "class Box<T>{value:T;constructor(v:T){this.value=v}}";
        let expected = concat!(
            "class Box<T> {\n",
            "  value: T;\n",
            "\n",
            "  constructor(v: T) {\n",
            "    this.value = v;\n",
            "  }\n",
            "}\n",
        );
        assert_eq!(fmt(input), expected);
    }

    // --- All JS features still work under TS parser ---

    #[test]
    fn test_js_const() {
        assert_eq!(fmt("const x=1;"), "const x = 1;\n");
    }

    #[test]
    fn test_js_function() {
        assert_eq!(
            fmt("function foo(a,b){return a+b}"),
            "function foo(a, b) {\n  return a + b;\n}\n"
        );
    }

    #[test]
    fn test_js_arrow() {
        assert_eq!(fmt("const f=x=>x+1;"), "const f = x => x + 1;\n");
    }

    #[test]
    fn test_js_if_else() {
        assert_eq!(
            fmt("if(x>0){y=1}else{y=2}"),
            "if (x > 0) {\n  y = 1;\n} else {\n  y = 2;\n}\n"
        );
    }

    #[test]
    fn test_js_for_loop() {
        assert_eq!(
            fmt("for(let i=0;i<10;i++){console.log(i)}"),
            "for (let i = 0; i < 10; i++) {\n  console.log(i);\n}\n"
        );
    }

    #[test]
    fn test_js_import() {
        assert_eq!(
            fmt("import {a,b} from 'mod';"),
            "import { a, b } from 'mod';\n"
        );
    }

    #[test]
    fn test_js_object() {
        assert_eq!(
            fmt("const obj={a:1,b:2};"),
            "const obj = {\n  a: 1,\n  b: 2,\n};\n"
        );
    }

    // --- Parse error ---

    #[test]
    fn test_parse_error() {
        let f = TypeScriptFormatter;
        let config = FormatConfig::default();
        assert!(f.format("{{{invalid", &config).is_err());
    }

    // --- Idempotent ---

    #[test]
    fn test_idempotent() {
        let input =
            "const x:number=1;\nfunction foo<T>(a:T):T{return a}\ninterface Foo{bar:string}";
        let first = fmt(input);
        let second = fmt(&first);
        assert_eq!(first, second);
    }

    // --- CRLF ---

    #[test]
    fn test_crlf() {
        let f = TypeScriptFormatter;
        let config = FormatConfig::default();
        let result = f
            .format(
                "const x: number = 1;\r\nconst y: string = 'hi';\r\n",
                &config,
            )
            .unwrap();
        assert!(result.contains("\r\n"));
    }

    // --- Blank lines between block-level ---

    #[test]
    fn test_blank_lines_between_blocks() {
        assert_eq!(
            fmt("interface A{}\ninterface B{}"),
            "interface A {}\n\ninterface B {}\n"
        );
    }

    // --- Export type/interface ---

    #[test]
    fn test_export_interface() {
        assert_eq!(
            fmt("export interface Foo{x:number}"),
            "export interface Foo {\n  x: number;\n}\n"
        );
    }

    #[test]
    fn test_export_type() {
        assert_eq!(fmt("export type ID=string;"), "export type ID = string;\n");
    }

    #[test]
    fn test_export_enum() {
        assert_eq!(
            fmt("export enum Dir{Up,Down}"),
            "export enum Dir {\n  Up,\n  Down,\n}\n"
        );
    }

    // --- TSX ---

    #[test]
    fn test_tsx_typed_component() {
        assert_eq!(
            fmt("const App: React.FC<Props> = () => {\n  return <div>Hello</div>;\n};"),
            "const App: React.FC<Props> = () => {\n  return <div>Hello</div>;\n};\n"
        );
    }

    #[test]
    fn test_tsx_jsx_element() {
        assert_eq!(
            fmt("const x = <div className=\"test\">Text</div>;"),
            "const x = <div className=\"test\">Text</div>;\n"
        );
    }

    #[test]
    fn test_tsx_self_closing_with_type() {
        assert_eq!(
            fmt("const x = <input type=\"text\" value={val} />;"),
            "const x = <input type=\"text\" value={val} />;\n"
        );
    }

    #[test]
    fn test_tsx_nested() {
        assert_eq!(
            fmt("const x = <ul><li>A</li><li>B</li></ul>;"),
            "const x = <ul>\n  <li>A</li>\n  <li>B</li>\n</ul>;\n"
        );
    }

    // --- Config: semicolons ---

    #[test]
    fn test_config_no_semicolons() {
        let config = ts_config(&[("semicolons", "false")]);
        assert_eq!(
            fmt_with(config, "const x:number=1;"),
            "const x: number = 1\n"
        );
    }

    #[test]
    fn test_config_semicolons_with_interface() {
        let config = ts_config(&[("semicolons", "false")]);
        assert_eq!(
            fmt_with(config, "interface User{name:string;age:number}"),
            "interface User {\n  name: string\n  age: number\n}\n"
        );
    }

    // --- Config: quote_style ---

    #[test]
    fn test_config_quote_style_single() {
        let config = ts_config(&[("quote_style", "single")]);
        assert_eq!(
            fmt_with(config, "const x: string = \"hello\";"),
            "const x: string = 'hello';\n"
        );
    }

    #[test]
    fn test_config_quote_style_double() {
        let config = ts_config(&[("quote_style", "double")]);
        assert_eq!(
            fmt_with(config, "const x: string = 'hello';"),
            "const x: string = \"hello\";\n"
        );
    }

    #[test]
    fn test_config_quote_style_import() {
        let config = ts_config(&[("quote_style", "single")]);
        assert_eq!(
            fmt_with(config, "import { Foo } from \"bar\";"),
            "import { Foo } from 'bar';\n"
        );
    }

    // --- Config: trailing_comma ---

    #[test]
    fn test_config_trailing_comma_off() {
        let config = ts_config(&[("trailing_comma", "false")]);
        assert_eq!(
            fmt_with(config, "const obj: Record<string, number> = {a:1,b:2};"),
            "const obj: Record<string, number> = {\n  a: 1,\n  b: 2\n};\n"
        );
    }

    #[test]
    fn test_config_trailing_comma_on() {
        let config = ts_config(&[("trailing_comma", "true")]);
        assert_eq!(
            fmt_with(config, "const obj: Record<string, number> = {a:1,b:2};"),
            "const obj: Record<string, number> = {\n  a: 1,\n  b: 2,\n};\n"
        );
    }

    #[test]
    fn test_config_trailing_comma_enum() {
        let config = ts_config(&[("trailing_comma", "false")]);
        assert_eq!(
            fmt_with(config, "enum Color{Red,Green,Blue}"),
            "enum Color {\n  Red,\n  Green,\n  Blue\n}\n"
        );
    }

    // --- Config: arrow_parens ---

    #[test]
    fn test_config_arrow_parens_always() {
        let config = ts_config(&[("arrow_parens", "true")]);
        assert_eq!(
            fmt_with(config, "const f = (x:number):number => x+1;"),
            "const f = (x: number): number => x + 1;\n"
        );
    }

    #[test]
    fn test_config_arrow_parens_avoid() {
        let config = ts_config(&[("arrow_parens", "false")]);
        assert_eq!(
            fmt_with(config, "const f = x => x+1;"),
            "const f = x => x + 1;\n"
        );
    }

    // --- Config: jsx_bracket_same_line ---

    #[test]
    fn test_config_jsx_bracket_same_line_true() {
        let config = ts_config(&[("jsx_bracket_same_line", "true")]);
        assert_eq!(
            fmt_with(
                config,
                "const x = <div className=\"app\" id={myId}><span>A</span></div>;"
            ),
            "const x = <div\n  className=\"app\"\n  id={myId}>\n  <span>A</span>\n</div>;\n"
        );
    }

    #[test]
    fn test_config_jsx_bracket_same_line_false() {
        let config = ts_config(&[("jsx_bracket_same_line", "false")]);
        assert_eq!(
            fmt_with(
                config,
                "const x = <div className=\"app\" id={myId}><span>A</span></div>;"
            ),
            "const x = <div\n  className=\"app\"\n  id={myId}\n>\n  <span>A</span>\n</div>;\n"
        );
    }

    // --- Config: indent_style (tab) ---

    #[test]
    fn test_config_indent_tab() {
        let config = FormatConfig {
            indent_style: Some(IndentStyle::Tab),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "function add(a:number,b:number):number{return a+b}"),
            "function add(a: number, b: number): number {\n\treturn a + b;\n}\n"
        );
    }

    #[test]
    fn test_config_indent_tab_interface() {
        let config = FormatConfig {
            indent_style: Some(IndentStyle::Tab),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "interface User{name:string;age:number}"),
            "interface User {\n\tname: string;\n\tage: number;\n}\n"
        );
    }

    // --- Config: indent_size ---

    #[test]
    fn test_config_indent_size_4() {
        let config = FormatConfig {
            indent_size: Some(4),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "function add(a:number,b:number):number{return a+b}"),
            "function add(a: number, b: number): number {\n    return a + b;\n}\n"
        );
    }

    #[test]
    fn test_config_indent_size_4_enum() {
        let config = FormatConfig {
            indent_size: Some(4),
            ..FormatConfig::default()
        };
        assert_eq!(
            fmt_with(config, "enum Color{Red,Green,Blue}"),
            "enum Color {\n    Red,\n    Green,\n    Blue,\n}\n"
        );
    }

    // --- Config: combined ---

    #[test]
    fn test_config_combined_no_semi_single_quote() {
        let config = ts_config(&[("semicolons", "false"), ("quote_style", "single")]);
        assert_eq!(
            fmt_with(config, "const msg: string = \"hello\";"),
            "const msg: string = 'hello'\n"
        );
    }

    #[test]
    fn test_config_combined_tab_4_no_trailing() {
        let mut config = ts_config(&[("trailing_comma", "false")]);
        config.indent_style = Some(IndentStyle::Tab);
        assert_eq!(
            fmt_with(config, "const obj: Record<string, number> = {a:1,b:2};"),
            "const obj: Record<string, number> = {\n\ta: 1,\n\tb: 2\n};\n"
        );
    }
}

#[cfg(feature = "export-plugin")]
pub fn typescript_plugin_metadata() -> PluginMetadata {
    let mut supported_options = reformat_api::formatter::common_option_descriptors();
    supported_options.extend([
        reformat_api::formatter::bool_option("semicolons"),
        reformat_api::formatter::bool_option("trailing_comma"),
        reformat_api::formatter::bool_option("arrow_parens"),
        reformat_api::formatter::enum_option("quote_style", &["single", "double"]),
        reformat_api::formatter::bool_option("jsx_bracket_same_line"),
        reformat_api::formatter::bool_option("bracket_spacing"),
        reformat_api::formatter::bool_option("object_curly_newline"),
        reformat_api::formatter::bool_option("array_bracket_newline"),
        reformat_api::formatter::enum_option(
            "quote_props",
            &["as-needed", "consistent", "preserve"],
        ),
        reformat_api::formatter::bool_option("single_attribute_per_line"),
        reformat_api::formatter::enum_option("operator_linebreak", &["before", "after"]),
        reformat_api::formatter::enum_option(
            "brace_style",
            &["same-line", "next-line", "stroustrup"],
        ),
        reformat_api::formatter::bool_option("type_annotation_spacing"),
    ]);

    PluginMetadata {
        name: "reformat-plugin-typescript".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        api_version: PLUGIN_API_VERSION,
        languages: vec![LanguageDescriptor {
            name: "typescript".into(),
            extensions: vec!["ts".into(), "tsx".into(), "flow".into()],
        }],
        supported_options,
    }
}

#[cfg(feature = "export-plugin")]
pub fn typescript_plugin_run(request: PluginRequest) -> PluginResponse {
    let source = match request.task.source_utf8() {
        Ok(source) => source,
        Err(error) => return PluginResponse::Error(error),
    };
    let config = match config_from_options(Language::TypeScript, &request.task.task.options) {
        Ok(config) => config,
        Err(error) => return PluginResponse::Error(PluginError::new(error)),
    };

    match ecma::format_source(
        source,
        &config,
        &tree_sitter_typescript::LANGUAGE_TSX.into(),
        request.task.task.mode,
    ) {
        Ok(code) => PluginResponse::Done(FormatOutput::from(code)),
        Err(error) => PluginResponse::Error(PluginError::new(error.to_string())),
    }
}

#[cfg(feature = "export-plugin")]
reformat_api::export_plugin!(typescript_plugin_metadata, typescript_plugin_run);

#[cfg(test)]
mod plugin_tests {
    use reformat_api::{ContentRef, FormatTask, PluginResponse, ResolvedTask};

    use super::*;

    #[test]
    fn metadata_declares_typescript_language() {
        let metadata = typescript_plugin_metadata();

        assert_eq!(metadata.name, "reformat-plugin-typescript");
        assert_eq!(metadata.languages[0].name, "typescript");
        assert_eq!(metadata.languages[0].extensions, vec!["ts", "tsx", "flow"]);
    }

    #[test]
    fn plugin_formats_typescript_with_common_and_language_options() {
        let response = typescript_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "typescript".into(),
                    mode: reformat_api::ExecutionMode::Strict,
                    filepath: Some("test.ts".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 32,
                    },
                    options: serde_json::json!({
                        "indent_size": "4",
                        "type_annotation_spacing": "false"
                    }),
                },
                source: "function f(x:number):number{return x}".into(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(
                    output.code_utf8().unwrap(),
                    "function f(x:number):number {\n    return x;\n}\n"
                );
            }
            PluginResponse::Spawn(_) => panic!("typescript plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }

    #[test]
    fn plugin_formats_valid_prefix_and_preserves_invalid_suffix_in_editor_mode() {
        let response = typescript_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "typescript".into(),
                    mode: reformat_api::ExecutionMode::Editor,
                    filepath: Some("test.ts".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 48,
                    },
                    options: serde_json::Value::Null,
                },
                source: b"const x:number=1;\nfunction broken(x:number {".to_vec(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(
                    output.code_utf8().unwrap(),
                    "const x: number = 1;\nfunction broken(x:number {\n"
                );
            }
            PluginResponse::Spawn(_) => panic!("typescript plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }
}
