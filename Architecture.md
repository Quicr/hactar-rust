# Architecture

The design follows a dataflow architecture where multiple tasks
communicate by sending messages to each other. This system is built on
top of BSP (Board Support Package) that interface with the HAL 
(Hardware
Abstraction Layer), which in turn interacts with the hardware.

* Tasks:
  Tasks are individual units of work that are executed periodically.
  Each task has specific information such execution interval, time
  budget, and memory budget.

* Channel:
  Channels are used for inter-task communication. They allow tasks to
  send and receive messages asynchronously.

* Metrics:
  Metrics are used to monitor the performance and resource usage of
  tasks as well as any other metrics in the system as a hole. The
  MetricsTask is responsible for periodically printing these metrics
  to the console and then resetting them.

The following diagram shows the basic architecture of the applications
components.

```mermaid
block-beta
    columns 1
    block: BSP:1
        columns 4
        KeyboardTask
        TextEditTask
        ChatMochaTask
        CryptoTask
        RenderTask
        NetLinkTask
        MgmtLinkTask
        StatusTask
        RandomTask
        MetricsTask
      PttTask
      CodecTask
    end
    block: base:1
        columns 4
        TaskMgr
        Channel
        Metrics
    end
```
## Tasks

### Render 

Render keeps track of all the text and graphics that need to be on 
the screen. The screen is divided up into 20 bands. It then 
periodically renders all the text and graphics into a pixel buffer 
that covers just one band. That buffer is then send to the BSP 
Display module to be displayed on the screen. A band is drawn 
every 10 ms giving a worst case frame rate of 5 fps.The screen is 
240 by 320. The SDI interface supports up to 10 MHz. 

Render has display status icons near the top of the screen and has 
a main text region that is used for displaying text messages as 
well as the text input region. The text input region is used for 
displaying data from the keyboard task as the user types.

The data transferred to the LCD is 16 bit color (5R,6G,5B) and the 
display has a LUT to move it to 18 bit color (6R,6G,6B).  

## Data Flows

The following diagrams show the data flow between tasks for various
operation. The labels on the arrows show the message type used in
the channel for communication.

### Outbound Text Message Data Flow

```mermaid
flowchart LR
    A[Keyboard] -->|Keypress| B[TextEdit]
    B -->|TextInput| C[ChatMocha]
    B -->|print_input| J[Render]
    B -->|print_clear_input| J[Render]
    C -->|print| J[Render]
    C -->|MoqPublishObject| F[NetLink]
    F --> G[NET CPU]
```

### Inbound Text Message Data Flow

```mermaid
flowchart LR
    A[NetLink] -->|MoqGotObject| C[ChatMocha]
    C -->|MoqGetObject| A
    A -->|MoqObject| C
    A -->|CurrentTime| C
    C -->|print| J[Render]
```

### Chat and Roster Channels

MoQ channel 0 is the roster track of this device. Channels 1 to 10 are the chat
tracks of the devices with ID 0 to 9, so the channel ID is the device ID plus 1.
When the relay becomes ready, ChatMocha sets up all 11 channels, one each time
that it runs, with a `MoqSetupChannel` message that NetLink sends to NET. NET
subscribes to them. Messages from any of the chat channels
are printed with the device ID in front, such as `3< Hello`.

After that, and once NET has sent the time, ChatMocha publishes one roster object.
It is JSON with the user ID, display name, device ID, time of joining and status.
For now the user ID is the device ID, and both are integers. It is published again
each time that the relay becomes ready. NET sends it back, and that is ignored.

Text that the user enters is only published on the channel for the device ID in
the EEPROM of this device. With any other device ID, the device can still receive
messages and publish its roster, but not send text.

### Outbound Audio Data Flow

```mermaid
flowchart LR
    A[Audio] -->|AudOut| B[Codec]
    B -->|EncAudOut| C[PTT]
    C -->|AudMsgOut| D[Crypto]
    D -->|EncAudMsgOut| F[NetLink]
```

### Inbound Audio Data Flow

```mermaid
flowchart LR
    A[NetLink] -->|EncAudMsgIn| B[Crypto]
    B -->|AudMsgIn| C[PTT]
    C -->|EncAudIn| J[Codec]
    J -->|AudIn| K[Audio]
```

### Management Data Flow

The MgmtLink task passes on messages from the MGMT CPU. It answers a
`MgmtPing` itself. The Status task uses `BatteryLevel` and `UsbConnected`.

```mermaid
flowchart LR
    A[MgmtLink] -->|MgmtPing| A
    A -->|BatteryLevel| B[Status]
    A -->|UsbConnected| B
```

### Status Data Flow

The Status task keeps track of the status of the device and sets the LED
to show it. It also shows the time of day on the top row of the display. NET sends
the `CurrentTime` about once a minute, and the task counts on from that each
second.

```mermaid
flowchart LR
    A[Buttons] -->|PttButton| B[Status]
    A -->|AiButton| B
    C[MgmtLink] -->|BatteryLevel| B
    C -->|UsbConnected| B
    D[Crypto] -->|TxtMsgIn| B
    F[NetLink] -->|CurrentTime| B
    B -->|print_status| J[Render]
    E[Keyboard] -->|Keypress| B
```

### Random Number Data Flow

The Random task keeps the random number generator, an HMAC_DRBG, that the other
tasks use. At startup it is seeded from the hardware random number generator and
the extra random value in the EEPROM. The task then adds 4 bytes from the hardware
to it every 400 ms. Each button and key message below adds the time it arrived, but
not which button or key it was. CurrentTime adds the time in the message. Tasks get random numbers by calling `task_data.random.fill()` or `task_data.random.u128()`, not by
sending a message.

```mermaid
flowchart LR
    A[Buttons] -->|PttButton| B[Random]
    A -->|AiButton| B
    A -->|VolUpButton| B
    A -->|VolDownButton| B
    E[Keyboard] -->|Keypress| B
    F[NetLink] -->|CurrentTime| B
```

### Group Selection Data Flow

TODO - describe how the group selection works

### Remote Storage Data Flows

TODO - describe flows for remote storage

# nstd

The `nstd` crate (`crates/nstd`) holds small `no_std`, allocation-free
building blocks shared by the other crates, such as the fixed capacity
`nstd::vec::Vec<T, N>`.

# Board Support and Hardware Abstraction Layers

The following diagram shows how the applications uses modules from the
BSP layer which in turn use the HAL layer to interact with the
hardware.

```mermaid
block-beta
    columns 1
    Application
    block: BSP
      columns 7
      Display
      Keyboard
      Buttons
      Info
      Audio
      Console
      NetLink
      MgmtLink
      Led
      Debug
      Battery
    end
    space
    block: HAL
      SPI
      GPIO
      ADC
      I2C
      I2S
      UART
      PWM
    end
    block: Hardware
      ILI9341 ("LCD\nILI9341")
      Switches
      LED ("LED\nRGB")
      M24C02 ("EEPROM\nMC24C02")
      WM8960 ("Audio\nM8960")
      CH340 ("USB\nCH340")
      NetCPU ("NetCPU\nESP32")
      MgmtCPU ("MgmtCPU\nSTM32F072")
    end
    Keyboard --> GPIO
    Display --> SPI
    Display --> GPIO
    Led --> GPIO
    Led --> PWM
    Debug --> GPIO
    Audio --> I2S
    Audio --> I2C
    Info --> I2C
    Battery --> ADC
    Console --> UART
    Buttons --> GPIO
    NetLink --> UART
    MgmtLink --> UART
    SPI --> ILI9341
    UART --> NetCPU
    UART --> MgmtCPU
    I2C --> WM8960
    I2S --> WM8960
    I2C --> M24C02
    GPIO --> Switches
    GPIO --> LED
    PWM --> LED
    UART --> CH340
```

