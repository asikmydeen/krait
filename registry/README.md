# The registry

`krait install NAME` and `krait search` look here, unless a project names another registry. Each
package has a folder with one folder for each version, such as `router/1.2.0`.

```sh
krait search                # what there is
krait install NAME          # in your project
krait publish --dry-run     # in your package: what would be published
krait publish
```

`krait publish` adds a commit with the package to this repository. If you may not push here, it
prints the commands for a pull request. A version never changes.

[docs/PACKAGES.md](../docs/PACKAGES.md) says what a package needs, and how to have a registry of
your own.
