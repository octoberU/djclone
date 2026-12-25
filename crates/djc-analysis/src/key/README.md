# Key detection

`keysh.bin` holds the trained weights of [keysh](https://github.com/dmckean44/keysh) 1.2.0 by dmckean44, licensed under [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/): share it with credit, under the same license, and not commercially.

Changed from the original: only the part that names the key is kept, and the values are stored in 16 bits. Each tensor is a 32-bit scale and then its values, in the order `net.rs` reads them.

`net.rs` and `notes.rs` do what the original Python code does (MIT, Copyright (c) 2026 dmckean44). On 160 songs both name the same key, with probabilities at most 0.02 apart.
