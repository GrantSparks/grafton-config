//! Reading with a schema that is only known when the program runs. The shared cases compare it with
//! structs.

use toml::Value;

use crate::{
    schema::{Field, Schema},
    support::{chain, in_time, load, message},
};

#[test]
fn a_schema_reads_no_more_than_it_needs() {
    in_time(|| {
        // Written out, this has 2^45 values.
        let config = load(&chain("{ a = '${NEXT}', b = '${NEXT}' }", 45, "1", false)).unwrap();
        let schema = (0..45).fold(Schema::Integer, |schema, _| {
            Schema::Table(vec![Field {
                name: "a".to_owned(),
                schema,
                required: true,
            }])
        });
        let value = config.extract_at_seed("k000", &schema).unwrap();
        let last = (0..45).fold(&value, |value, _| &value["a"]);
        assert_eq!(last, &Value::Integer(1));
        let expected = "default.toml:2:29: `k000.b` is set, but nothing reads it";
        assert_eq!(message(config.deny_unused()), expected);
    });
}
