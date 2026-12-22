"""Keep absolute links in copied Markdown and navigate inside the rendered paper."""


def on_page_markdown(markdown, page, **kwargs):
    if page.file.src_uri == "whitepaper.md":
        return markdown.replace(
            "https://postfiat.org/whitepaper/figures/", "assets/whitepaper/"
        ).replace("https://postfiat.org/whitepaper/#", "#")
