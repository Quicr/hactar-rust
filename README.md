# bare-rust

Bare rust project for STM32

Read the [Architecture.md](Architecture.md) document for more
information.

# Installations

```sh
rustup update
rustup target add thumbv6m-none-eabi
rustup target add thumbv7em-none-eabihf
```

```sh
brew install probe-rs-tools
or
cargo install probe-rs-tools 
```

# Run local

```sh
cargo run --bin ui --no-default-features --features bsp/board-sim,hal/stm32f405,hal/std,bsp/std,ui/std,ui/exit
```

# Build all

```sh
make
```


# Running UI on Board

Connect up the stlink to board. Note the first version of dev board 
has stlink clk and data pins swaped. 

```sh
make flash-ev19-dev
```

In a separate window, on a mac, can monitor USB console with the ctl 
program from the link repo

```sh
cargo run -- monitor ui 
```

To exit screen, hit ESC


# Running with GDB

From in the main directory, start

```sh
openocd -f crates/ui/openocd.cfg
```

and leave running. Then in another window do

```sh
cd crates/ui; cargo run --bin ui --no-default-features --features bsp/board-hactar19,hal/stm32f405 --target=thumbv7em-none-eabihf
```

# MGMT Chip

Do not use the MGMT code in this repo yet. Use mgmt code from link 
repo. 



# Notes

Useful things to look at size of binary:

```aiignore
cd crates/ui
cargo build  --release  --no-default-features --features bsp/board-hactar19,hal/stm32f405 --target=thumbv7em-none-eabihf 
arm-none-eabi-size ../../target/thumbv7em-none-eabihf/release/ui 
cargo nm --release -- -a -n

cargo objdump --release  --bin ui --no-default-features --features bsp/board-hactar19,hal/stm32f405 --target=thumbv7em-none-eabihf  --  --disassemble-symbols="ui::fib::fib::h66fa5b0d20d9db18"  --source   --demangle

cargo objdump  --bin ui --no-default-features --features bsp/board-hactar19,hal/stm32f405 --target=thumbv7em-none-eabihf  --  --disassemble-symbols="ui::fib::fib::hc749cb1bc8cd917c"  --source   --demangle

```
