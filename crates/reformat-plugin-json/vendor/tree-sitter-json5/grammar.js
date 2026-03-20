/// <reference types="tree-sitter-cli/dsl" />
// @ts-check

module.exports = grammar({
  name: "json5",

  rules: {
    // TODO: add the actual grammar rules
    source_file: $ => "hello"
  }
});
