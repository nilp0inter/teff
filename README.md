<h1 align="center">
  <img src="crates/teff-desktop/icons/128x128.png" width="72" alt=""><br>
  Teff
</h1>

<p align="center">
  <strong>Comments and suggested edits for Markdown, right in your Git repo.</strong><br>
  Review offline. No account or Teff server required.
</p>

<p align="center">
  <a href="https://nilp0inter.github.io/teff/"><strong>Try Teff in your browser</strong></a> ·
  <a href="https://github.com/nilp0inter/teff/releases/latest">Download for Linux or macOS</a> ·
  <a href="docs/README.md">Documentation</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/review-dark.png">
  <img src="docs/images/review.png" alt="Teff shows a discussion beside a highlighted phrase and an inline suggestion to replace “primary branch” with “main branch”.">
</picture>

## The review stays with the file

Teff is a desktop editor that saves comments, suggestions, and decisions as footnotes in the same `.md` file as your text. Share the file through Git and your teammates get the discussion, too.

You can still read and edit the document in your favorite Markdown editor. In Teff, the conversation appears in the margin beside the words it refers to.

## Review your first change

1. **Ask a question.** Select a phrase and click **Comment**. Replies appear beside the passage.
2. **Suggest a rewrite.** Select a sentence and click **Suggest**. Type your version directly in the document.
3. **Decide what stays.** Click **Accept** to apply the change or **Reject** to keep the original. You can revisit either decision in **Comment history**.

[Try it with a sample document](https://nilp0inter.github.io/teff/) or [open your own Markdown files](docs/user-guide.md#run-the-desktop-app).

## Work with your team

- **[Share reviews through Git](docs/git-workflow.md)** · Work offline and sync later. Teff flags conflicting edits for you to resolve.
- **[Check reviews in CI](docs/ci.md)** · Catch broken review data and suggestions that refer to text that changed.
- **[Connect an AI assistant](docs/mcp.md)** · Use an MCP client to leave comments and propose edits alongside human reviewers.
