# Tutorial: Authoring Your First Canon

In this hands-on lesson, you will create a small repository, write your first
Canon Clerk rule from scratch, and run `canon-clerk validate` to verify it.
No prior experience with Canon Clerk or YAML frontmatter is required.

## What You Will Build

By the end of this 10-minute exercise, you will have a working `.canons/`
directory containing a rule that checks Markdown files for broken headings.

## Step 1: Initialize a Scratch Directory

Open your terminal and create a new folder:

```bash
mkdir my-first-canon && cd my-first-canon
git init
mkdir .canons
```

You should see an empty `.canons/` directory when you run `ls -a`.

## Step 2: Write the Canon File

Create `.canons/headings-must-use-sentence-case.canon.md` and paste the
following content:

```markdown
---
trigger-policy-chain:
  - allow: "**/*.md"
---

# Markdown Headings Must Use Sentence Case

Every level-2 heading (`##`) in documentation files MUST use sentence case
so readers can scan sections consistently.
```

Notice the `---` fence at the top: that block is called YAML frontmatter, and
it tells Canon Clerk which files this rule applies to.

## Step 3: Validate Your Rule

Run the static validator to confirm your file conforms to the specification:

```bash
canon-clerk validate
```

You should see `PASS` with zero errors. Congratulations—you just authored and
validated your first canon! Try changing `allow: "**/*.md"` to an invalid key
to see how the linter reports helpful remediation hints.
