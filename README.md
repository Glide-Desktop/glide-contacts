# Glide Contacts

The contacts of a paired phone on the [Glide desktop](https://github.com/Glide-Desktop):
search by name, number or e-mail, copy any field, start a text message or a call
on the phone. It only reads: contacts are changed on the phone itself.

[Glide Phone](https://github.com/Glide-Desktop/glide-phone-desktop) receives the
contacts and keeps them as vCards in
`$XDG_DATA_HOME/kpeoplevcard/glide-phone-<device>/`. This app follows that folder
and asks the `org.glide.Phone` service which phones are connected; without the
service the saved contacts still show.

## Build

```sh
cargo build --release
```

The shared crates come from a tag of
[glide-libs](https://github.com/Glide-Desktop/glide-libs). To build against a
checkout of glide-libs next to this one, create `.cargo/config.toml` (ignored
by git):

```toml
[patch."https://github.com/Glide-Desktop/glide-libs"]
glide-config = { path = "../glide-libs/crates/glide-config" }
glide-sdk = { path = "../glide-libs/crates/glide-sdk" }
```
