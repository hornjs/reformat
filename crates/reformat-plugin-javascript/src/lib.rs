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

pub struct JavaScriptFormatter;

impl Formatter for JavaScriptFormatter {
    fn format(&self, source: &str, config: &FormatConfig) -> Result<String> {
        ecma::format_source(
            source,
            config,
            &tree_sitter_javascript::LANGUAGE.into(),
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
    use reformat_api::formatter::{FormatConfig, Formatter};

    fn fmt(input: &str) -> String {
        let f = JavaScriptFormatter;
        let config = FormatConfig::default();
        f.format(input, &config).unwrap()
    }

    fn fmt_no_semi(input: &str) -> String {
        let f = JavaScriptFormatter;
        let config = js_config(&[("semicolons", "false")]);
        f.format(input, &config).unwrap()
    }

    fn fmt_with(config: FormatConfig, input: &str) -> String {
        let f = JavaScriptFormatter;
        f.format(input, &config).unwrap()
    }

    fn js_config(options: &[(&str, &str)]) -> FormatConfig {
        let mut config = FormatConfig::default();
        for (key, value) in options {
            config.set_language_option(*key, *value);
        }
        config
    }

    // --- Variable declarations ---

    #[test]
    fn test_const_declaration() {
        assert_eq!(fmt("const x=1;"), "const x = 1;\n");
    }

    #[test]
    fn test_let_declaration() {
        assert_eq!(fmt("let y='hello';"), "let y = 'hello';\n");
    }

    #[test]
    fn test_var_declaration() {
        assert_eq!(fmt("var z=true;"), "var z = true;\n");
    }

    #[test]
    fn test_multiple_declarators() {
        assert_eq!(fmt("const a=1,b=2;"), "const a = 1, b = 2;\n");
    }

    #[test]
    fn test_uninitialized() {
        assert_eq!(fmt("let x;"), "let x;\n");
    }

    // --- Function declarations ---

    #[test]
    fn test_function_declaration() {
        assert_eq!(
            fmt("function foo(a,b){return a+b}"),
            "function foo(a, b) {\n  return a + b;\n}\n"
        );
    }

    #[test]
    fn test_function_empty_body() {
        assert_eq!(fmt("function noop(){}"), "function noop() {}\n");
    }

    #[test]
    fn test_async_function() {
        assert_eq!(
            fmt("async function foo(){await bar()}"),
            "async function foo() {\n  await bar();\n}\n"
        );
    }

    // --- Arrow functions ---

    #[test]
    fn test_arrow_single_param_no_parens() {
        assert_eq!(fmt("const f=x=>x+1;"), "const f = x => x + 1;\n");
    }

    #[test]
    fn test_arrow_single_param_with_parens_config() {
        let config = js_config(&[("arrow_parens", "true")]);
        assert_eq!(
            fmt_with(config, "const f=x=>x+1;"),
            "const f = (x) => x + 1;\n"
        );
    }

    #[test]
    fn test_arrow_multi_params() {
        assert_eq!(
            fmt("const g=(a,b)=>{return a}"),
            "const g = (a, b) => {\n  return a;\n};\n"
        );
    }

    #[test]
    fn test_arrow_no_params() {
        assert_eq!(fmt("const h=()=>42;"), "const h = () => 42;\n");
    }

    // --- Expression statement ---

    #[test]
    fn test_expression_statement() {
        assert_eq!(fmt("console.log('hello');"), "console.log('hello');\n");
    }

    // --- if / else ---

    #[test]
    fn test_if_else() {
        assert_eq!(
            fmt("if(x>0){y=1}else{y=2}"),
            "if (x > 0) {\n  y = 1;\n} else {\n  y = 2;\n}\n"
        );
    }

    #[test]
    fn test_if_else_if() {
        assert_eq!(
            fmt("if(a){x()}else if(b){y()}else{z()}"),
            "if (a) {\n  x();\n} else if (b) {\n  y();\n} else {\n  z();\n}\n"
        );
    }

    // --- Loops ---

    #[test]
    fn test_for_loop() {
        assert_eq!(
            fmt("for(let i=0;i<10;i++){console.log(i)}"),
            "for (let i = 0; i < 10; i++) {\n  console.log(i);\n}\n"
        );
    }

    #[test]
    fn test_for_of() {
        assert_eq!(
            fmt("for(const k of arr){console.log(k)}"),
            "for (const k of arr) {\n  console.log(k);\n}\n"
        );
    }

    #[test]
    fn test_while_loop() {
        assert_eq!(fmt("while(true){break}"), "while (true) {\n  break;\n}\n");
    }

    #[test]
    fn test_do_while() {
        assert_eq!(
            fmt("do{x++}while(x<10)"),
            "do {\n  x++;\n} while (x < 10);\n"
        );
    }

    // --- Switch ---

    #[test]
    fn test_switch() {
        assert_eq!(
            fmt("switch(x){case 1:break;default:return}"),
            "switch (x) {\n  case 1:\n    break;\n  default:\n    return;\n}\n"
        );
    }

    // --- Try/catch/finally ---

    #[test]
    fn test_try_catch_finally() {
        assert_eq!(
            fmt("try{foo()}catch(e){bar()}finally{baz()}"),
            "try {\n  foo();\n} catch (e) {\n  bar();\n} finally {\n  baz();\n}\n"
        );
    }

    // --- Object literal ---

    #[test]
    fn test_object_literal() {
        assert_eq!(
            fmt("const obj={a:1,b:2};"),
            "const obj = {\n  a: 1,\n  b: 2,\n};\n"
        );
    }

    #[test]
    fn test_empty_object() {
        assert_eq!(fmt("const obj={};"), "const obj = {};\n");
    }

    #[test]
    fn test_object_no_trailing_comma() {
        let config = js_config(&[("trailing_comma", "false")]);
        assert_eq!(
            fmt_with(config, "const obj={a:1,b:2};"),
            "const obj = {\n  a: 1,\n  b: 2\n};\n"
        );
    }

    // --- Array literal ---

    #[test]
    fn test_short_array_inline() {
        assert_eq!(fmt("const arr=[1,2,3];"), "const arr = [1, 2, 3];\n");
    }

    #[test]
    fn test_long_array_expanded() {
        assert_eq!(
            fmt("const arr=[1,2,3,4];"),
            "const arr = [\n  1,\n  2,\n  3,\n  4,\n];\n"
        );
    }

    #[test]
    fn test_empty_array() {
        assert_eq!(fmt("const arr=[];"), "const arr = [];\n");
    }

    // --- Import / Export ---

    #[test]
    fn test_import() {
        assert_eq!(
            fmt("import {a,b} from 'mod';"),
            "import { a, b } from 'mod';\n"
        );
    }

    #[test]
    fn test_export_default_function() {
        assert_eq!(
            fmt("export default function foo(){}"),
            "export default function foo() {}\n"
        );
    }

    #[test]
    fn test_export_const() {
        assert_eq!(fmt("export const x=1;"), "export const x = 1;\n");
    }

    // --- Class ---

    #[test]
    fn test_class_declaration() {
        let input = "class Foo extends Bar{constructor(){super()}method(){return 1}}";
        let expected = concat!(
            "class Foo extends Bar {\n",
            "  constructor() {\n",
            "    super();\n",
            "  }\n",
            "\n",
            "  method() {\n",
            "    return 1;\n",
            "  }\n",
            "}\n",
        );
        assert_eq!(fmt(input), expected);
    }

    // --- No semicolons ---

    #[test]
    fn test_no_semicolons() {
        assert_eq!(fmt_no_semi("const x=1;"), "const x = 1\n");
    }

    // --- Parse error ---

    #[test]
    fn test_parse_error() {
        let f = JavaScriptFormatter;
        let config = FormatConfig::default();
        assert!(f.format("{{{invalid", &config).is_err());
    }

    // --- CRLF detection ---

    #[test]
    fn test_auto_detect_crlf() {
        let f = JavaScriptFormatter;
        let config = FormatConfig::default();
        let result = f
            .format("const x = 1;\r\nconst y = 2;\r\n", &config)
            .unwrap();
        assert!(result.contains("\r\n"));
    }

    // --- Ternary ---

    #[test]
    fn test_ternary() {
        assert_eq!(fmt("const x=a?b:c;"), "const x = a ? b : c;\n");
    }

    // --- Comment ---

    #[test]
    fn test_comment() {
        assert_eq!(fmt("// hello"), "// hello\n");
    }

    #[test]
    fn test_jsdoc_comment() {
        assert_eq!(
            fmt("/**\n * hi\n */\nconst x=1;"),
            "/**\n * hi\n */\nconst x = 1;\n"
        );
    }

    // --- Blank lines between block-level ---

    #[test]
    fn test_blank_lines_between_functions() {
        assert_eq!(
            fmt("function a(){}\nfunction b(){}"),
            "function a() {}\n\nfunction b() {}\n"
        );
    }

    // --- JSX ---

    #[test]
    fn test_jsx_simple_element() {
        assert_eq!(
            fmt("const x = <div>Hello</div>;"),
            "const x = <div>Hello</div>;\n"
        );
    }

    #[test]
    fn test_jsx_self_closing() {
        assert_eq!(
            fmt("const x = <img src=\"logo.png\" alt=\"Logo\" />;"),
            "const x = <img src=\"logo.png\" alt=\"Logo\" />;\n"
        );
    }

    #[test]
    fn test_jsx_nested_elements() {
        assert_eq!(
            fmt("const x = <div><p>A</p><p>B</p></div>;"),
            "const x = <div>\n  <p>A</p>\n  <p>B</p>\n</div>;\n"
        );
    }

    #[test]
    fn test_jsx_expression() {
        assert_eq!(
            fmt("const x = <h1>Hello {name}</h1>;"),
            "const x = <h1>Hello {name}</h1>;\n"
        );
    }

    #[test]
    fn test_jsx_attributes() {
        assert_eq!(
            fmt("const x = <div className=\"app\" id={myId}>Text</div>;"),
            "const x = <div className=\"app\" id={myId}>Text</div>;\n"
        );
    }

    #[test]
    fn test_jsx_fragment() {
        assert_eq!(
            fmt("const x = <><li>A</li><li>B</li></>;"),
            "const x = <>\n  <li>A</li>\n  <li>B</li>\n</>;\n"
        );
    }

    #[test]
    fn test_jsx_conditional_expression() {
        assert_eq!(
            fmt("const x = <div>{active && <span>On</span>}</div>;"),
            "const x = <div>{active && <span>On</span>}</div>;\n"
        );
    }

    #[test]
    fn test_jsx_return_statement() {
        assert_eq!(
            fmt(
                "function App() {\n  return (\n    <div>\n      <h1>Title</h1>\n    </div>\n  );\n}"
            ),
            "function App() {\n  return (<div>\n    <h1>Title</h1>\n  </div>);\n}\n"
        );
    }

    #[test]
    fn test_jsx_bracket_same_line_true() {
        let config = js_config(&[("jsx_bracket_same_line", "true")]);
        assert_eq!(
            fmt_with(
                config,
                "const x = <div className=\"app\" id={myId}><span>A</span></div>;"
            ),
            "const x = <div\n  className=\"app\"\n  id={myId}>\n  <span>A</span>\n</div>;\n"
        );
    }

    #[test]
    fn test_jsx_bracket_same_line_false() {
        let config = js_config(&[("jsx_bracket_same_line", "false")]);
        assert_eq!(
            fmt_with(
                config,
                "const x = <div className=\"app\" id={myId}><span>A</span></div>;"
            ),
            "const x = <div\n  className=\"app\"\n  id={myId}\n>\n  <span>A</span>\n</div>;\n"
        );
    }

    // --- Quote style ---

    #[test]
    fn test_quote_style_to_single() {
        let config = js_config(&[("quote_style", "single")]);
        assert_eq!(
            fmt_with(config, "const x = \"hello\";"),
            "const x = 'hello';\n"
        );
    }

    #[test]
    fn test_quote_style_to_double() {
        let config = js_config(&[("quote_style", "double")]);
        assert_eq!(
            fmt_with(config, "const x = 'hello';"),
            "const x = \"hello\";\n"
        );
    }

    #[test]
    fn test_quote_style_preserves_when_conflict() {
        // "it's" 不能转为单引号，因为内容含未转义的单引号
        let config = js_config(&[("quote_style", "single")]);
        assert_eq!(
            fmt_with(config, "const x = \"it's\";"),
            "const x = \"it's\";\n"
        );
    }

    #[test]
    fn test_quote_style_unescape() {
        // 转为双引号时，原来的 \' 变为 '
        let config = js_config(&[("quote_style", "double")]);
        assert_eq!(
            fmt_with(config, r"const x = 'it\'s';"),
            "const x = \"it's\";\n"
        );
    }

    #[test]
    fn test_quote_style_none_preserves() {
        // quote_style = None 时保持原样
        assert_eq!(fmt("const x = \"hello\";"), "const x = \"hello\";\n");
        assert_eq!(fmt("const x = 'hello';"), "const x = 'hello';\n");
    }

    #[test]
    fn test_quote_style_import() {
        let config = js_config(&[("quote_style", "single")]);
        assert_eq!(
            fmt_with(config, "import { foo } from \"bar\";"),
            "import { foo } from 'bar';\n"
        );
    }
}

#[cfg(feature = "export-plugin")]
pub fn javascript_plugin_metadata() -> PluginMetadata {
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
        name: "reformat-plugin-javascript".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        api_version: PLUGIN_API_VERSION,
        languages: vec![LanguageDescriptor {
            name: "javascript".into(),
            extensions: vec!["js".into(), "mjs".into(), "cjs".into(), "jsx".into()],
        }],
        supported_options,
    }
}

#[cfg(feature = "export-plugin")]
pub fn javascript_plugin_run(request: PluginRequest) -> PluginResponse {
    let source = match request.task.source_utf8() {
        Ok(source) => source,
        Err(error) => return PluginResponse::Error(error),
    };
    let config = match config_from_options(Language::JavaScript, &request.task.task.options) {
        Ok(config) => config,
        Err(error) => return PluginResponse::Error(PluginError::new(error)),
    };

    match ecma::format_source(
        source,
        &config,
        &tree_sitter_javascript::LANGUAGE.into(),
        request.task.task.mode,
    ) {
        Ok(code) => PluginResponse::Done(FormatOutput::from(code)),
        Err(error) => PluginResponse::Error(PluginError::new(error.to_string())),
    }
}

#[cfg(feature = "export-plugin")]
reformat_api::export_plugin!(javascript_plugin_metadata, javascript_plugin_run);

#[cfg(test)]
mod plugin_tests {
    use reformat_api::{ContentRef, FormatTask, PluginResponse, ResolvedTask};

    use super::*;

    #[test]
    fn metadata_declares_javascript_language() {
        let metadata = javascript_plugin_metadata();

        assert_eq!(metadata.name, "reformat-plugin-javascript");
        assert_eq!(metadata.languages[0].name, "javascript");
        assert_eq!(
            metadata.languages[0].extensions,
            vec!["js", "mjs", "cjs", "jsx"]
        );
    }

    #[test]
    fn plugin_formats_javascript_with_common_and_language_options() {
        let response = javascript_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "javascript".into(),
                    mode: reformat_api::ExecutionMode::Strict,
                    filepath: Some("test.js".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 18,
                    },
                    options: serde_json::json!({
                        "indent_size": "4",
                        "semicolons": "false"
                    }),
                },
                source: "if(x){console.log(x)}".into(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(
                    output.code_utf8().unwrap(),
                    "if (x) {\n    console.log(x)\n}\n"
                );
            }
            PluginResponse::Spawn(_) => panic!("javascript plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }

    #[test]
    fn plugin_returns_original_source_in_editor_mode_on_parse_error() {
        let response = javascript_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "javascript".into(),
                    mode: reformat_api::ExecutionMode::Editor,
                    filepath: Some("test.js".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 11,
                    },
                    options: serde_json::Value::Null,
                },
                source: b"if (x { y()".to_vec(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(output.code_utf8().unwrap(), "if (x { y()\n");
            }
            PluginResponse::Spawn(_) => panic!("javascript plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }

    #[test]
    fn plugin_formats_valid_prefix_and_preserves_invalid_suffix_in_editor_mode() {
        let response = javascript_plugin_run(reformat_api::PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "javascript".into(),
                    mode: reformat_api::ExecutionMode::Editor,
                    filepath: Some("test.js".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 28,
                    },
                    options: serde_json::Value::Null,
                },
                source: b"const x=1;\nif (x { y()".to_vec(),
            },
            child_results: Vec::new(),
        });

        match response {
            PluginResponse::Done(output) => {
                assert_eq!(output.code_utf8().unwrap(), "const x = 1;\nif (x { y()\n");
            }
            PluginResponse::Spawn(_) => panic!("javascript plugin should not spawn child tasks"),
            PluginResponse::Error(error) => panic!("unexpected plugin error: {}", error.message),
        }
    }
}
