# Analyzer journal

The [project site](https://ctc-oss.github.io/fapolicy-analyzer/) hosts GUI walkthroughs and component articles. The [user guide](https://github.com/ctc-oss/fapolicy-analyzer/wiki/User-Guide) is maintained separately and ships with the Python desktop.

The walkthroughs show the packaged Python and GTK3 interface unless they identify the [Rust and GTK4 prototype](site/content/posts/rust-gtk4.md). For prototype articles, follow the [source build instructions](../crates/gui/README.md) and identify any optional features needed to reproduce the example.

## Preview a change

Use the same Hugo Extended version as the [Pages workflow](../.github/workflows/pages.yml), currently 0.123.1. The templates, styles, scripts, screenshots and sample log live in this repository. Hugo can build the site offline.

Run the following from the repository root.

```sh
cd doc/site
hugo server --buildDrafts
```

Open the address Hugo prints, including the project subpath. For a production check, run the following from `doc/site`.

```sh
hugo --gc --minify --panicOnWarning --environment production
```

Hugo writes the output to `public/`. Keep generated files out of commits. The Pages workflow builds pull requests. It deploys from `master` in the upstream repository using the base URL supplied by GitHub Pages.

## Write an article

1. From `doc/site`, run `hugo new content posts/my-task.md`. Choose a descriptive filename because it becomes part of the public URL.
2. Fill in the title, date and a short description. Set `series` to `How-to` for a task or `Deep dive` for a component. Reuse a `topic` from a related article where possible. The article list groups by date, newest first. An optional positive `weight` controls ordering within a day.
3. Place a sanitized PNG in `assets/images/`. Use its filename for `cover`. Include the full screenshot in the article. The thumbnail can show a detail, so the full view should be available to readers.
4. Link to the new article from the appropriate menu in `content/docs/_index.md` and related posts. Remove `draft: true` when it is ready. When moving an article, keep the old path in its `aliases`.
5. Check the article at desktop and phone widths and in both themes. Verify menu labels and captions against the interface shown. Test the image viewer, tab order, search and links. Also read the article with JavaScript disabled.

### Article examples

```markdown
[Inspect the policy]({{< relref "posts/rules.md" >}})

{{< shot "rules-viewer.png" "Rules View with four numbered decisions" "Read the exception before the denial." >}}

{{< note "Important" >}}
The confirmation dialog includes staged changes from every tool.
{{< /note >}}

{{< check "Which rule is evaluated first?" >}}
An earlier match can settle the request before a later rule is reached.
{{< /check >}}
```

The note labels are `Tip`, `Note`, `Important` and `Warning`. Use a warning before an action with consequences for the host. Use `{{< sample >}}` to link to the synthetic log in `static/examples/access.log`. Its partial and rejected records are intentional. If you change the example, update the articles and captures that use it.

The homepage feature is selected by `params.featured` in `hugo.toml`. Its optional `diagram` is a file under `static/`. Otherwise the feature uses the article cover. The article text, search index and RSS feed come from the same Markdown.
