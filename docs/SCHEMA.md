# Application JSON schemas

`saanru schema generate` turns a versioned schema into source code for Saanru,
Python, Node.js or Rust. The same quotation request and response can move
between languages as JSON. The example defines `QuoteRequest` and
`QuoteResponse`. [Quotation schema](../examples/schema/quote.toml)

```toml
version = 1

[enums]
Currency = ["Eur", "Usd"]

[records.QuoteRequest]
sku = "text"
units = "i32"
currency = "Currency"
```

With a copy of the schema in an existing Saanru project, generate the files in their destination directories.

```sh
saanru install json@0.2.2
saanru schema generate quote.toml --out src/models.snru
saanru schema generate quote.toml --out models.py
saanru schema generate quote.toml --out models.mjs
saanru schema generate quote.toml --out models.rs
```

Generation writes one file. The destination directory must exist. Saanru checks
generated Saanru code against the destination project's installed `json`
package before replacing the output. Python uses its standard `json` library
and frozen dataclasses. Node.js uses ECMAScript modules and the built-in
`JSON` object. Add `serde_json = "1"` to the Rust consumer's dependencies.

Use `decode_QuoteRequest` to go from JSON text to a record and
`encode_QuoteResponse` to return a response as JSON. Saanru and Rust decoders
return a `Result`, Python raises `ValueError`, and Node throws an exception.
Saanru and Rust encoders borrow a typed record. A Python service can return a quotation as follows.

```python
from models import QuoteResponse, decode_QuoteRequest, encode_QuoteResponse

request = decode_QuoteRequest('{"sku":"tea","units":2,"currency":"Usd"}')
reply = QuoteResponse(accepted=True, currency=request.currency, total_cents=350)
print(encode_QuoteResponse(reply))
```

## Wire format and compatibility

Records are JSON objects. Fields are required and can hold `text`, `bool`,
`i32` or a declared enum. An enum is a string containing the variant name.
`i32` accepts a JSON number whose parsed value is integral and in the signed
32-bit range. Numeric strings and booleans fail that check. Use Unicode
scalar text. Format and syntax errors follow each host's JSON parser.
A missing or invalid field names the record and field, for example
`QuoteRequest.units: expected i32`.

Readers ignore unknown fields. Repeated keys use the last value. Encoders
emit only the declared fields. Consumers compare the decoded values. JSON
member ordering, whitespace and Unicode escaping can vary across hosts.
Version 1 supports flat records and string enums. Record type names and
variants begin with an uppercase ASCII letter, field names with a lowercase
one. Generated source identifiers must be valid in all target languages.

```sh
saanru schema check previous.toml quote.toml
```

The check permits new standalone records and enums. It reports removal of a
type, a field addition, removal or type change on an existing record, and
any change to an existing enum. These rules cover two-way exchange and
downstream callers that construct records or match all variants. The schema
format version belongs to the generator. Application protocol versioning
belongs to the application. SQL adapters, HTTP routing and nested transport
records have separate requirements.
