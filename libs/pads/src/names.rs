//! What is on a controller. The names don't say which make it is, as in Bevy: `south` is the lowest of the four buttons, whether that
//! is A, B or ✕.

#[macro_export]
macro_rules! names {
    ($(#[$doc:meta])* $kind:ident { $($(#[$note:meta])* $one:ident = $name:literal,)* }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $kind { $($(#[$note])* $one,)* }

        impl $kind {
            pub const ALL: &'static [Self] = &[$(Self::$one,)*];

            pub fn name(self) -> &'static str {
                match self { $(Self::$one => $name,)* }
            }

            pub fn parse(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$one),)* _ => None }
            }
        }

        impl std::fmt::Display for $kind {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.name())
            }
        }
    };
}
pub use names;

names! {
    /// Something that can be pressed
    Button {
        South = "south",
        East = "east",
        North = "north",
        West = "west",
        /// The third and sixth button of those with two rows of three
        C = "c",
        Z = "z",
        /// Above the index finger, and the one below it, which often knows how far it is pressed
        LeftTrigger = "left-trigger",
        RightTrigger = "right-trigger",
        LeftTrigger2 = "left-trigger2",
        RightTrigger2 = "right-trigger2",
        Select = "select",
        Start = "start",
        /// The one in the middle, with the logo. It is for the system, and games don't get it.
        Mode = "mode",
        LeftThumb = "left-thumb",
        RightThumb = "right-thumb",
        DPadUp = "dpad-up",
        DPadDown = "dpad-down",
        DPadLeft = "dpad-left",
        DPadRight = "dpad-right",
        /// For pictures and videos
        Share = "share",
        /// A surface that can be pressed
        Touchpad = "touchpad",
        /// At the back
        Paddle1 = "paddle1",
        Paddle2 = "paddle2",
        Paddle3 = "paddle3",
        Paddle4 = "paddle4",
    }
}

impl Button {
    pub const COUNT: usize = Self::ALL.len();
    pub const DPAD: [Self; 4] = [
        Self::DPadUp,
        Self::DPadDown,
        Self::DPadLeft,
        Self::DPadRight,
    ];
    pub const FACE: [Self; 4] = [Self::South, Self::East, Self::North, Self::West];

    pub fn index(self) -> usize {
        self as usize
    }
}

/// What a game can ask for
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Input {
    Button(Button),
    LeftStick,
    RightStick,
    /// The four directions as one
    Dpad,
    /// Further axes, such as a throttle and a rudder. They stay where they are.
    LeftZ,
    RightZ,
    /// How far something was rolled, in pixels
    Ball,
    /// How the controller is held, as if that was a stick
    Tilt,
    /// How fast it is turned, in degrees per second around three axes
    Gyro,
    /// What pulls on it, in g
    Accelerometer,
}

impl Input {
    const OTHERS: [(Self, &'static str); 9] = [
        (Self::LeftStick, "left-stick"),
        (Self::RightStick, "right-stick"),
        (Self::Dpad, "dpad"),
        (Self::LeftZ, "left-z"),
        (Self::RightZ, "right-z"),
        (Self::Ball, "trackball"),
        (Self::Tilt, "tilt"),
        (Self::Gyro, "gyro"),
        (Self::Accelerometer, "accelerometer"),
    ];

    pub fn name(self) -> &'static str {
        if let Self::Button(button) = self {
            return button.name();
        }
        let other = Self::OTHERS.iter().find(|(input, _)| *input == self);
        other.map_or("", |(_, name)| name)
    }

    pub fn parse(name: &str) -> Option<Self> {
        let other = Self::OTHERS.iter().find(|(_, other)| *other == name);
        let button = || Button::parse(name).map(Self::Button);
        other.map(|(input, _)| *input).or_else(button)
    }

    pub fn is_motion(self) -> bool {
        matches!(self, Self::Tilt | Self::Gyro | Self::Accelerometer)
    }
}

names! {
    /// What is written on the buttons of a controller, by the towns where that is from, like our themes
    Lettering {
        Generic = "generic",
        /// A is at the bottom, and B on the right.
        Redmond = "redmond",
        /// A is on the right, and B at the bottom.
        Kyoto = "kyoto",
        /// ✕, ○, △ and □
        Tokyo = "tokyo",
    }
}

impl Lettering {
    /// From the number of the maker of a USB or Bluetooth device, or else from its name
    pub fn of(vendor: u16, name: &str) -> Self {
        match vendor {
            0x045e => return Self::Redmond,
            0x054c => return Self::Tokyo,
            0x057e => return Self::Kyoto,
            _ => {}
        }
        let name = name.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
        if has(&["xbox", "x-box", "xinput"]) {
            Self::Redmond
        } else if has(&["playstation", "dualshock", "dualsense", "ps3", "ps4", "ps5"]) {
            Self::Tokyo
        } else if has(&["nintendo", "joy-con", "switch pro", "snes"]) {
            Self::Kyoto
        } else {
            Self::Generic
        }
    }

    /// What is written on a button
    pub fn label(self, button: Button) -> &'static str {
        use Button as B;
        match (self, button) {
            (Self::Kyoto, B::South) => "B",
            (Self::Kyoto, B::East) => "A",
            (Self::Kyoto, B::North) => "X",
            (Self::Kyoto, B::West) => "Y",
            (Self::Kyoto, B::LeftTrigger) => "L",
            (Self::Kyoto, B::RightTrigger) => "R",
            (Self::Kyoto, B::LeftTrigger2) => "ZL",
            (Self::Kyoto, B::RightTrigger2) => "ZR",
            (Self::Kyoto, B::Select) => "−",
            (Self::Kyoto, B::Start) => "+",
            (Self::Tokyo, B::South) => "✕",
            (Self::Tokyo, B::East) => "○",
            (Self::Tokyo, B::North) => "△",
            (Self::Tokyo, B::West) => "□",
            (Self::Tokyo | Self::Generic, B::LeftTrigger) => "L1",
            (Self::Tokyo | Self::Generic, B::RightTrigger) => "R1",
            (Self::Tokyo | Self::Generic, B::LeftTrigger2) => "L2",
            (Self::Tokyo | Self::Generic, B::RightTrigger2) => "R2",
            (Self::Tokyo, B::Start) => "Options",
            (Self::Tokyo, B::Select) => "Create",
            (Self::Redmond, B::LeftTrigger) => "LB",
            (Self::Redmond, B::RightTrigger) => "RB",
            (Self::Redmond, B::LeftTrigger2) => "LT",
            (Self::Redmond, B::RightTrigger2) => "RT",
            (Self::Redmond, B::Select) => "View",
            (Self::Redmond, B::Start) => "Menu",
            (_, B::South) => "A",
            (_, B::East) => "B",
            (_, B::North) => "Y",
            (_, B::West) => "X",
            (_, B::C) => "C",
            (_, B::Z) => "Z",
            (_, B::Select) => "Select",
            (_, B::Start) => "Start",
            (_, B::Mode) => "Home",
            (_, B::LeftThumb) => "L3",
            (_, B::RightThumb) => "R3",
            (_, B::DPadUp) => "↑",
            (_, B::DPadDown) => "↓",
            (_, B::DPadLeft) => "←",
            (_, B::DPadRight) => "→",
            (_, B::Share) => "Share",
            (_, B::Touchpad) => "Touchpad",
            (_, B::Paddle1) => "P1",
            (_, B::Paddle2) => "P2",
            (_, B::Paddle3) => "P3",
            (_, B::Paddle4) => "P4",
        }
    }

    /// The color that people know the button by, as a class of its text
    pub fn color(self, button: Button) -> Option<&'static str> {
        Some(match (self, button) {
            (Self::Redmond, Button::South) => "text-green-400",
            (Self::Redmond, Button::East) => "text-red-400",
            (Self::Redmond, Button::West) => "text-blue-400",
            (Self::Redmond, Button::North) => "text-yellow-400",
            (Self::Tokyo, Button::South) => "text-blue-300",
            (Self::Tokyo, Button::East) => "text-red-400",
            (Self::Tokyo, Button::West) => "text-pink-300",
            (Self::Tokyo, Button::North) => "text-emerald-400",
            _ => return None,
        })
    }

    /// The button that means yes, and the one that means no or goes back. With A on the right, people expect them the other way round.
    pub fn yes_and_no(self) -> (Button, Button) {
        match self {
            Self::Kyoto => (Button::East, Button::South),
            _ => (Button::South, Button::East),
        }
    }
}
