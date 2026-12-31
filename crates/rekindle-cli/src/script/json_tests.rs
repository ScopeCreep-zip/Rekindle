use super::*;

#[test]
fn conversion_errors_are_values_and_do_not_abort_the_script() {
    let lua = Lua::new();
    lua.globals().set("json", install(&lua).unwrap()).unwrap();
    lua.load(
        r#"
        local value, err = json.decode("{")
        assert(value == nil and type(err) == "string")
        value, err = json.encode(function() end)
        assert(value == nil and type(err) == "string")
        local cycle = {}; cycle.self = cycle
        value, err = json.encode(cycle)
        assert(value == nil and type(err) == "string")
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn pretty_encoding_and_null_decoding_follow_the_script_contract() {
    let lua = Lua::new();
    lua.globals().set("json", install(&lua).unwrap()).unwrap();
    lua.load(
        r#"
        assert(json.encode({}) == "{}")
        assert(json.encode({ list = json.array() }) == '{"list":[]}')
        assert(json.encode(json.array({ 1 })) == "[1]")
        assert(json.encode(json.decode('{"list":[]}')) == '{"list":[]}')
        local none, err = json.encode(json.array({ x = 1 }))
        assert(none == nil and type(err) == "string")
        assert(json.encode({1, 2}) == "[1,2]")
        assert(json.encode({x = 1}, {indent = true}) == '{\n  "x": 1\n}')
        assert(json.decode("null") == nil)
        local values = json.decode("[1,null,2]")
        assert(#values == 2 and values[1] == 1 and values[2] == 2)
    "#,
    )
    .exec()
    .unwrap();
}
