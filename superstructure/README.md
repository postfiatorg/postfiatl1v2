# Component manifests

Each component of this repository declares itself here, in one small file. SuperStructure, the map of Post Fiat inside Task Node, reads these files. Nothing about a component has to be guessed from file names.

## Layout

```
superstructure/
  product.toml              this repository as a product
  <component-id>/
    component.toml          one component
```

The folder name is the component's id.

## What a component declares

| Key | Meaning |
| --- | --- |
| `id`, `title`, `kind` | Its name. `kind` is `feature`, `module`, `service`, `library` or `tooling`. |
| `core` | `true` if safety or money rests on it. A core component must have a spec. |
| `owner` | The Task Node handle or `pf` address of the person responsible. |
| `visibility` | `community`, `team` or `restricted`. |
| `depends_on` | Other components it cannot work without, where the code does not already show it. |
| `[spec] path` | **The one spec document.** This is the document the Text Improvement Harness scores. |
| `[[docs]] path` | Other documents: repair notes, designs, runbooks. |
| `[code] paths` | Folders that are this component's code. |
| `[code] keywords` | For a feature spread across folders: source files that name a keyword belong to it. |
| `[[proofs]] package`, `covers` | A Lean package, and which code paths its model is tied to. |
| `[[verification]] path`, `kind` | An adversarial harness, a fuzz harness, or an evidence packet. |
| `[[live]]` | What runs it: a deployment record (`path`), a service (`unit`), or a contract (`address`, `chain`). |
| `[[posts]] url` | Published blog or research posts about it. |

## What a component does not declare

These are read from the tools and must never be typed in:

- its status, last change, open pull requests and test results;
- the harness score of its spec;
- whether its Lean package passes the checker;
- whether its services are running.

## Rules

1. A pull request that adds a component adds its folder here.
2. A pull request that adds or replaces a spec updates `[spec] path`.
3. Every folder under `crates/` is claimed by one component.
4. Run `scripts/check-superstructure` before pushing. It fails on a manifest that is malformed or points at something that does not exist. It reports core components with no spec as gaps.

## Posts

A `[[posts]]` entry is the public address of a published post, exactly as the site serves it. Drafts and unpublished posts are not listed. `scripts/check-superstructure --check-urls` fetches each one and fails on any that does not answer.
