# Understanding Canons: A Beginner's Introduction

If you are new to Canon Clerk, you may be wondering what a "canon" actually is
and why teams write rules in plain Markdown instead of writing another linter
plugin. This page explains the core ideas from first principles—no prior
background in static analysis or automated code review is assumed.

## What Is a Canon?

In everyday English, a *canon* is an accepted body of rules or principles. In
Canon Clerk, a canon is simply a short Markdown file stored in your repository
that states one clear engineering rule—for example, *"Every new API endpoint
must include a rate-limit test."*

Instead of translating that rule into hundreds of lines of custom AST-parsing
code, you write it in plain English so both teammates and automated review
tools can read the exact same source of truth.

## Why Separate Rules from Code?

Traditional linters are great at checking syntax (like missing semicolons or
unused imports), because syntax rules are easy to express mechanically. Many
important team agreements, however, are **semantic**—they depend on what a
change *means*, not just how it is formatted.

By storing each rule as a small, focused Markdown document:
- **New team members** can browse `.canons/` to learn the repository's standards.
- **Automated reviews** stay grounded in explicit, version-controlled rules
  rather than ad-hoc guesswork.
- **Exceptions** can be documented right alongside the rule so nobody has to
  hunt through old chat threads to understand why a rule exists.
