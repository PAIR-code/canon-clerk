# Getting Started: Build a Tiny CLI Greeter in Rust

Welcome! If you have just installed Rust and want to build your first command-line
program step by step, this walkthrough is for you. We will start from an empty
project and finish with a working binary that greets a name you pass in.

## Prerequisites

Make sure `cargo --version` prints a version number in your terminal. If not,
install Rust using `rustup` before continuing.

## Step 1: Create a New Cargo Project

Run the following command to generate a starter project:

```bash
cargo new greeter
cd greeter
```

Cargo creates a `src/main.rs` file containing a "Hello, world!" starter program.

## Step 2: Read a Command-Line Argument

Open `src/main.rs` in your editor and replace its contents with:

```rust
use std::env;

fn main() {
    let name = env::args().nth(1).unwrap_or_else(|| "friend".to_string());
    println!("Hello, {name}!");
}
```

Here, `env::args()` gives you the words typed after the program name, and
`nth(1)` grabs the first argument (index 0 is the program itself).

## Step 3: Run Your Program

Try running it both with and without a name:

```bash
cargo run
cargo run -- Ada
```

You should see `Hello, friend!` followed by `Hello, Ada!`. Next, try adding a
second argument to customize the punctuation at the end of the greeting.
