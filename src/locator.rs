// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Anuna Research

//! Plan locator: parse and detect plan references from CLI input.
//!
//! Supports four input patterns:
//! - `hence://{passphrase}[?name=N&bootstrap=addr]` — P2P URI with passphrase
//! - `word1-word2-word3-word4` — bare BIP-39 passphrase (shorthand for hence://{passphrase})
//! - `https://hence.run/p/{token}` or `hence.run/p/{token}` — hence.run hosted plan
//! - local file path — any other string treated as a filesystem path
//!
//! Implements CON-007.4 (plan locator / URI scheme).

/// BIP-39 English wordlist (2048 words, sorted).
/// Used for bare passphrase detection.
const BIP39_WORDLIST: &[&str; 2048] = &[
    "abandon", "ability", "able", "about", "above", "absent", "absorb", "abstract",
    "absurd", "abuse", "access", "accident", "account", "accuse", "achieve", "acid",
    "acoustic", "acquire", "across", "act", "action", "actor", "actress", "actual",
    "adapt", "add", "addict", "address", "adjust", "admit", "adult", "advance",
    "advice", "aerobic", "affair", "afford", "afraid", "again", "age", "agent",
    "agree", "ahead", "aim", "air", "airport", "aisle", "alarm", "album",
    "alcohol", "alert", "alien", "all", "alley", "allow", "almost", "alone",
    "alpha", "already", "also", "alter", "always", "amateur", "amazing", "among",
    "amount", "amused", "analyst", "anchor", "ancient", "anger", "angle", "angry",
    "animal", "ankle", "announce", "annual", "another", "answer", "antenna", "antique",
    "anxiety", "any", "apart", "apology", "appear", "apple", "approve", "april",
    "arch", "arctic", "area", "arena", "argue", "arm", "armed", "armor",
    "army", "around", "arrange", "arrest", "arrive", "arrow", "art", "artefact",
    "artist", "artwork", "ask", "aspect", "assault", "asset", "assist", "assume",
    "asthma", "athlete", "atom", "attack", "attend", "attitude", "attract", "auction",
    "audit", "august", "aunt", "author", "auto", "autumn", "average", "avocado",
    "avoid", "awake", "aware", "away", "awesome", "awful", "awkward", "axis",
    "baby", "bachelor", "bacon", "badge", "bag", "balance", "balcony", "ball",
    "bamboo", "banana", "banner", "bar", "barely", "bargain", "barrel", "base",
    "basic", "basket", "battle", "beach", "bean", "beauty", "because", "become",
    "beef", "before", "begin", "behave", "behind", "believe", "below", "belt",
    "bench", "benefit", "best", "betray", "better", "between", "beyond", "bicycle",
    "bid", "bike", "bind", "biology", "bird", "birth", "bitter", "black",
    "blade", "blame", "blanket", "blast", "bleak", "bless", "blind", "blood",
    "blossom", "blouse", "blue", "blur", "blush", "board", "boat", "body",
    "boil", "bomb", "bone", "bonus", "book", "boost", "border", "boring",
    "borrow", "boss", "bottom", "bounce", "box", "boy", "bracket", "brain",
    "brand", "brass", "brave", "bread", "breeze", "brick", "bridge", "brief",
    "bright", "bring", "brisk", "broccoli", "broken", "bronze", "broom", "brother",
    "brown", "brush", "bubble", "buddy", "budget", "buffalo", "build", "bulb",
    "bulk", "bullet", "bundle", "bunker", "burden", "burger", "burst", "bus",
    "business", "busy", "butter", "buyer", "buzz", "cabbage", "cabin", "cable",
    "cactus", "cage", "cake", "call", "calm", "camera", "camp", "can",
    "canal", "cancel", "candy", "cannon", "canoe", "canvas", "canyon", "capable",
    "capital", "captain", "car", "carbon", "card", "cargo", "carpet", "carry",
    "cart", "case", "cash", "casino", "castle", "casual", "cat", "catalog",
    "catch", "category", "cattle", "caught", "cause", "caution", "cave", "ceiling",
    "celery", "cement", "census", "century", "cereal", "certain", "chair", "chalk",
    "champion", "change", "chaos", "chapter", "charge", "chase", "chat", "cheap",
    "check", "cheese", "chef", "cherry", "chest", "chicken", "chief", "child",
    "chimney", "choice", "choose", "chronic", "chuckle", "chunk", "churn", "cigar",
    "cinnamon", "circle", "citizen", "city", "civil", "claim", "clap", "clarify",
    "claw", "clay", "clean", "clerk", "clever", "click", "client", "cliff",
    "climb", "clinic", "clip", "clock", "clog", "close", "cloth", "cloud",
    "clown", "club", "clump", "cluster", "clutch", "coach", "coast", "coconut",
    "code", "coffee", "coil", "coin", "collect", "color", "column", "combine",
    "come", "comfort", "comic", "common", "company", "concert", "conduct", "confirm",
    "congress", "connect", "consider", "control", "convince", "cook", "cool", "copper",
    "copy", "coral", "core", "corn", "correct", "cost", "cotton", "couch",
    "country", "couple", "course", "cousin", "cover", "coyote", "crack", "cradle",
    "craft", "cram", "crane", "crash", "crater", "crawl", "crazy", "cream",
    "credit", "creek", "crew", "cricket", "crime", "crisp", "critic", "crop",
    "cross", "crouch", "crowd", "crucial", "cruel", "cruise", "crumble", "crunch",
    "crush", "cry", "crystal", "cube", "culture", "cup", "cupboard", "curious",
    "current", "curtain", "curve", "cushion", "custom", "cute", "cycle", "dad",
    "damage", "damp", "dance", "danger", "daring", "dash", "daughter", "dawn",
    "day", "deal", "debate", "debris", "decade", "december", "decide", "decline",
    "decorate", "decrease", "deer", "defense", "define", "defy", "degree", "delay",
    "deliver", "demand", "demise", "denial", "dentist", "deny", "depart", "depend",
    "deposit", "depth", "deputy", "derive", "describe", "desert", "design", "desk",
    "despair", "destroy", "detail", "detect", "develop", "device", "devote", "diagram",
    "dial", "diamond", "diary", "dice", "diesel", "diet", "differ", "digital",
    "dignity", "dilemma", "dinner", "dinosaur", "direct", "dirt", "disagree", "discover",
    "disease", "dish", "dismiss", "disorder", "display", "distance", "divert", "divide",
    "divorce", "dizzy", "doctor", "document", "dog", "doll", "dolphin", "domain",
    "donate", "donkey", "donor", "door", "dose", "double", "dove", "draft",
    "dragon", "drama", "drastic", "draw", "dream", "dress", "drift", "drill",
    "drink", "drip", "drive", "drop", "drum", "dry", "duck", "dumb",
    "dune", "during", "dust", "dutch", "duty", "dwarf", "dynamic", "eager",
    "eagle", "early", "earn", "earth", "easily", "east", "easy", "echo",
    "ecology", "economy", "edge", "edit", "educate", "effort", "egg", "eight",
    "either", "elbow", "elder", "electric", "elegant", "element", "elephant", "elevator",
    "elite", "else", "embark", "embody", "embrace", "emerge", "emotion", "employ",
    "empower", "empty", "enable", "enact", "end", "endless", "endorse", "enemy",
    "energy", "enforce", "engage", "engine", "enhance", "enjoy", "enlist", "enough",
    "enrich", "enroll", "ensure", "enter", "entire", "entry", "envelope", "episode",
    "equal", "equip", "era", "erase", "erode", "erosion", "error", "erupt",
    "escape", "essay", "essence", "estate", "eternal", "ethics", "evidence", "evil",
    "evoke", "evolve", "exact", "example", "excess", "exchange", "excite", "exclude",
    "excuse", "execute", "exercise", "exhaust", "exhibit", "exile", "exist", "exit",
    "exotic", "expand", "expect", "expire", "explain", "expose", "express", "extend",
    "extra", "eye", "eyebrow", "fabric", "face", "faculty", "fade", "faint",
    "faith", "fall", "false", "fame", "family", "famous", "fan", "fancy",
    "fantasy", "farm", "fashion", "fat", "fatal", "father", "fatigue", "fault",
    "favorite", "feature", "february", "federal", "fee", "feed", "feel", "female",
    "fence", "festival", "fetch", "fever", "few", "fiber", "fiction", "field",
    "figure", "file", "film", "filter", "final", "find", "fine", "finger",
    "finish", "fire", "firm", "first", "fiscal", "fish", "fit", "fitness",
    "fix", "flag", "flame", "flash", "flat", "flavor", "flee", "flight",
    "flip", "float", "flock", "floor", "flower", "fluid", "flush", "fly",
    "foam", "focus", "fog", "foil", "fold", "follow", "food", "foot",
    "force", "forest", "forget", "fork", "fortune", "forum", "forward", "fossil",
    "foster", "found", "fox", "fragile", "frame", "frequent", "fresh", "friend",
    "fringe", "frog", "front", "frost", "frown", "frozen", "fruit", "fuel",
    "fun", "funny", "furnace", "fury", "future", "gadget", "gain", "galaxy",
    "gallery", "game", "gap", "garage", "garbage", "garden", "garlic", "garment",
    "gas", "gasp", "gate", "gather", "gauge", "gaze", "general", "genius",
    "genre", "gentle", "genuine", "gesture", "ghost", "giant", "gift", "giggle",
    "ginger", "giraffe", "girl", "give", "glad", "glance", "glare", "glass",
    "glide", "glimpse", "globe", "gloom", "glory", "glove", "glow", "glue",
    "goat", "goddess", "gold", "good", "goose", "gorilla", "gospel", "gossip",
    "govern", "gown", "grab", "grace", "grain", "grant", "grape", "grass",
    "gravity", "great", "green", "grid", "grief", "grit", "grocery", "group",
    "grow", "grunt", "guard", "guess", "guide", "guilt", "guitar", "gun",
    "gym", "habit", "hair", "half", "hammer", "hamster", "hand", "happy",
    "harbor", "hard", "harsh", "harvest", "hat", "have", "hawk", "hazard",
    "head", "health", "heart", "heavy", "hedgehog", "height", "hello", "helmet",
    "help", "hen", "hero", "hidden", "high", "hill", "hint", "hip",
    "hire", "history", "hobby", "hockey", "hold", "hole", "holiday", "hollow",
    "home", "honey", "hood", "hope", "horn", "horror", "horse", "hospital",
    "host", "hotel", "hour", "hover", "hub", "huge", "human", "humble",
    "humor", "hundred", "hungry", "hunt", "hurdle", "hurry", "hurt", "husband",
    "hybrid", "ice", "icon", "idea", "identify", "idle", "ignore", "ill",
    "illegal", "illness", "image", "imitate", "immense", "immune", "impact", "impose",
    "improve", "impulse", "inch", "include", "income", "increase", "index", "indicate",
    "indoor", "industry", "infant", "inflict", "inform", "inhale", "inherit", "initial",
    "inject", "injury", "inmate", "inner", "innocent", "input", "inquiry", "insane",
    "insect", "inside", "inspire", "install", "intact", "interest", "into", "invest",
    "invite", "involve", "iron", "island", "isolate", "issue", "item", "ivory",
    "jacket", "jaguar", "jar", "jazz", "jealous", "jeans", "jelly", "jewel",
    "job", "join", "joke", "journey", "joy", "judge", "juice", "jump",
    "jungle", "junior", "junk", "just", "kangaroo", "keen", "keep", "ketchup",
    "key", "kick", "kid", "kidney", "kind", "kingdom", "kiss", "kit",
    "kitchen", "kite", "kitten", "kiwi", "knee", "knife", "knock", "know",
    "lab", "label", "labor", "ladder", "lady", "lake", "lamp", "language",
    "laptop", "large", "later", "latin", "laugh", "laundry", "lava", "law",
    "lawn", "lawsuit", "layer", "lazy", "leader", "leaf", "learn", "leave",
    "lecture", "left", "leg", "legal", "legend", "leisure", "lemon", "lend",
    "length", "lens", "leopard", "lesson", "letter", "level", "liar", "liberty",
    "library", "license", "life", "lift", "light", "like", "limb", "limit",
    "link", "lion", "liquid", "list", "little", "live", "lizard", "load",
    "loan", "lobster", "local", "lock", "logic", "lonely", "long", "loop",
    "lottery", "loud", "lounge", "love", "loyal", "lucky", "luggage", "lumber",
    "lunar", "lunch", "luxury", "lyrics", "machine", "mad", "magic", "magnet",
    "maid", "mail", "main", "major", "make", "mammal", "man", "manage",
    "mandate", "mango", "mansion", "manual", "maple", "marble", "march", "margin",
    "marine", "market", "marriage", "mask", "mass", "master", "match", "material",
    "math", "matrix", "matter", "maximum", "maze", "meadow", "mean", "measure",
    "meat", "mechanic", "medal", "media", "melody", "melt", "member", "memory",
    "mention", "menu", "mercy", "merge", "merit", "merry", "mesh", "message",
    "metal", "method", "middle", "midnight", "milk", "million", "mimic", "mind",
    "minimum", "minor", "minute", "miracle", "mirror", "misery", "miss", "mistake",
    "mix", "mixed", "mixture", "mobile", "model", "modify", "mom", "moment",
    "monitor", "monkey", "monster", "month", "moon", "moral", "more", "morning",
    "mosquito", "mother", "motion", "motor", "mountain", "mouse", "move", "movie",
    "much", "muffin", "mule", "multiply", "muscle", "museum", "mushroom", "music",
    "must", "mutual", "myself", "mystery", "myth", "naive", "name", "napkin",
    "narrow", "nasty", "nation", "nature", "near", "neck", "need", "negative",
    "neglect", "neither", "nephew", "nerve", "nest", "net", "network", "neutral",
    "never", "news", "next", "nice", "night", "noble", "noise", "nominee",
    "noodle", "normal", "north", "nose", "notable", "note", "nothing", "notice",
    "novel", "now", "nuclear", "number", "nurse", "nut", "oak", "obey",
    "object", "oblige", "obscure", "observe", "obtain", "obvious", "occur", "ocean",
    "october", "odor", "off", "offer", "office", "often", "oil", "okay",
    "old", "olive", "olympic", "omit", "once", "one", "onion", "online",
    "only", "open", "opera", "opinion", "oppose", "option", "orange", "orbit",
    "orchard", "order", "ordinary", "organ", "orient", "original", "orphan", "ostrich",
    "other", "outdoor", "outer", "output", "outside", "oval", "oven", "over",
    "own", "owner", "oxygen", "oyster", "ozone", "pact", "paddle", "page",
    "pair", "palace", "palm", "panda", "panel", "panic", "panther", "paper",
    "parade", "parent", "park", "parrot", "party", "pass", "patch", "path",
    "patient", "patrol", "pattern", "pause", "pave", "payment", "peace", "peanut",
    "pear", "peasant", "pelican", "pen", "penalty", "pencil", "people", "pepper",
    "perfect", "permit", "person", "pet", "phone", "photo", "phrase", "physical",
    "piano", "picnic", "picture", "piece", "pig", "pigeon", "pill", "pilot",
    "pink", "pioneer", "pipe", "pistol", "pitch", "pizza", "place", "planet",
    "plastic", "plate", "play", "please", "pledge", "pluck", "plug", "plunge",
    "poem", "poet", "point", "polar", "pole", "police", "pond", "pony",
    "pool", "popular", "portion", "position", "possible", "post", "potato", "pottery",
    "poverty", "powder", "power", "practice", "praise", "predict", "prefer", "prepare",
    "present", "pretty", "prevent", "price", "pride", "primary", "print", "priority",
    "prison", "private", "prize", "problem", "process", "produce", "profit", "program",
    "project", "promote", "proof", "property", "prosper", "protect", "proud", "provide",
    "public", "pudding", "pull", "pulp", "pulse", "pumpkin", "punch", "pupil",
    "puppy", "purchase", "purity", "purpose", "purse", "push", "put", "puzzle",
    "pyramid", "quality", "quantum", "quarter", "question", "quick", "quit", "quiz",
    "quote", "rabbit", "raccoon", "race", "rack", "radar", "radio", "rail",
    "rain", "raise", "rally", "ramp", "ranch", "random", "range", "rapid",
    "rare", "rate", "rather", "raven", "raw", "razor", "ready", "real",
    "reason", "rebel", "rebuild", "recall", "receive", "recipe", "record", "recycle",
    "reduce", "reflect", "reform", "refuse", "region", "regret", "regular", "reject",
    "relax", "release", "relief", "rely", "remain", "remember", "remind", "remove",
    "render", "renew", "rent", "reopen", "repair", "repeat", "replace", "report",
    "require", "rescue", "resemble", "resist", "resource", "response", "result", "retire",
    "retreat", "return", "reunion", "reveal", "review", "reward", "rhythm", "rib",
    "ribbon", "rice", "rich", "ride", "ridge", "rifle", "right", "rigid",
    "ring", "riot", "ripple", "risk", "ritual", "rival", "river", "road",
    "roast", "robot", "robust", "rocket", "romance", "roof", "rookie", "room",
    "rose", "rotate", "rough", "round", "route", "royal", "rubber", "rude",
    "rug", "rule", "run", "runway", "rural", "sad", "saddle", "sadness",
    "safe", "sail", "salad", "salmon", "salon", "salt", "salute", "same",
    "sample", "sand", "satisfy", "satoshi", "sauce", "sausage", "save", "say",
    "scale", "scan", "scare", "scatter", "scene", "scheme", "school", "science",
    "scissors", "scorpion", "scout", "scrap", "screen", "script", "scrub", "sea",
    "search", "season", "seat", "second", "secret", "section", "security", "seed",
    "seek", "segment", "select", "sell", "seminar", "senior", "sense", "sentence",
    "series", "service", "session", "settle", "setup", "seven", "shadow", "shaft",
    "shallow", "share", "shed", "shell", "sheriff", "shield", "shift", "shine",
    "ship", "shiver", "shock", "shoe", "shoot", "shop", "short", "shoulder",
    "shove", "shrimp", "shrug", "shuffle", "shy", "sibling", "sick", "side",
    "siege", "sight", "sign", "silent", "silk", "silly", "silver", "similar",
    "simple", "since", "sing", "siren", "sister", "situate", "six", "size",
    "skate", "sketch", "ski", "skill", "skin", "skirt", "skull", "slab",
    "slam", "sleep", "slender", "slice", "slide", "slight", "slim", "slogan",
    "slot", "slow", "slush", "small", "smart", "smile", "smoke", "smooth",
    "snack", "snake", "snap", "sniff", "snow", "soap", "soccer", "social",
    "sock", "soda", "soft", "solar", "soldier", "solid", "solution", "solve",
    "someone", "song", "soon", "sorry", "sort", "soul", "sound", "soup",
    "source", "south", "space", "spare", "spatial", "spawn", "speak", "special",
    "speed", "spell", "spend", "sphere", "spice", "spider", "spike", "spin",
    "spirit", "split", "spoil", "sponsor", "spoon", "sport", "spot", "spray",
    "spread", "spring", "spy", "square", "squeeze", "squirrel", "stable", "stadium",
    "staff", "stage", "stairs", "stamp", "stand", "start", "state", "stay",
    "steak", "steel", "stem", "step", "stereo", "stick", "still", "sting",
    "stock", "stomach", "stone", "stool", "story", "stove", "strategy", "street",
    "strike", "strong", "struggle", "student", "stuff", "stumble", "style", "subject",
    "submit", "subway", "success", "such", "sudden", "suffer", "sugar", "suggest",
    "suit", "summer", "sun", "sunny", "sunset", "super", "supply", "supreme",
    "sure", "surface", "surge", "surprise", "surround", "survey", "suspect", "sustain",
    "swallow", "swamp", "swap", "swarm", "swear", "sweet", "swift", "swim",
    "swing", "switch", "sword", "symbol", "symptom", "syrup", "system", "table",
    "tackle", "tag", "tail", "talent", "talk", "tank", "tape", "target",
    "task", "taste", "tattoo", "taxi", "teach", "team", "tell", "ten",
    "tenant", "tennis", "tent", "term", "test", "text", "thank", "that",
    "theme", "then", "theory", "there", "they", "thing", "this", "thought",
    "three", "thrive", "throw", "thumb", "thunder", "ticket", "tide", "tiger",
    "tilt", "timber", "time", "tiny", "tip", "tired", "tissue", "title",
    "toast", "tobacco", "today", "toddler", "toe", "together", "toilet", "token",
    "tomato", "tomorrow", "tone", "tongue", "tonight", "tool", "tooth", "top",
    "topic", "topple", "torch", "tornado", "tortoise", "toss", "total", "tourist",
    "toward", "tower", "town", "toy", "track", "trade", "traffic", "tragic",
    "train", "transfer", "trap", "trash", "travel", "tray", "treat", "tree",
    "trend", "trial", "tribe", "trick", "trigger", "trim", "trip", "trophy",
    "trouble", "truck", "true", "truly", "trumpet", "trust", "truth", "try",
    "tube", "tuition", "tumble", "tuna", "tunnel", "turkey", "turn", "turtle",
    "twelve", "twenty", "twice", "twin", "twist", "two", "type", "typical",
    "ugly", "umbrella", "unable", "unaware", "uncle", "uncover", "under", "undo",
    "unfair", "unfold", "unhappy", "uniform", "unique", "unit", "universe", "unknown",
    "unlock", "until", "unusual", "unveil", "update", "upgrade", "uphold", "upon",
    "upper", "upset", "urban", "urge", "usage", "use", "used", "useful",
    "useless", "usual", "utility", "vacant", "vacuum", "vague", "valid", "valley",
    "valve", "van", "vanish", "vapor", "various", "vast", "vault", "vehicle",
    "velvet", "vendor", "venture", "venue", "verb", "verify", "version", "very",
    "vessel", "veteran", "viable", "vibrant", "vicious", "victory", "video", "view",
    "village", "vintage", "violin", "virtual", "virus", "visa", "visit", "visual",
    "vital", "vivid", "vocal", "voice", "void", "volcano", "volume", "vote",
    "voyage", "wage", "wagon", "wait", "walk", "wall", "walnut", "want",
    "warfare", "warm", "warrior", "wash", "wasp", "waste", "water", "wave",
    "way", "wealth", "weapon", "wear", "weasel", "weather", "web", "wedding",
    "weekend", "weird", "welcome", "west", "wet", "whale", "what", "wheat",
    "wheel", "when", "where", "whip", "whisper", "wide", "width", "wife",
    "wild", "will", "win", "window", "wine", "wing", "wink", "winner",
    "winter", "wire", "wisdom", "wise", "wish", "witness", "wolf", "woman",
    "wonder", "wood", "wool", "word", "work", "world", "worry", "worth",
    "wrap", "wreck", "wrestle", "wrist", "write", "wrong", "yard", "year",
    "yellow", "you", "young", "youth", "zebra", "zero", "zone", "zoo",
];

/// Check whether a word is in the BIP-39 English wordlist.
fn is_bip39_word(word: &str) -> bool {
    BIP39_WORDLIST.binary_search(&word).is_ok()
}

// ── PlanLocator ──────────────────────────────────────────────

/// A parsed plan locator — the resolved form of a CLI input string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanLocator {
    /// P2P passphrase-based plan (from hence:// URI or bare passphrase).
    P2P {
        /// The 4-word BIP-39 passphrase (hyphen-separated).
        passphrase: String,
        /// Optional human-readable plan name.
        name: Option<String>,
        /// Optional bootstrap peer hints (multiaddr or host:port).
        bootstrap: Vec<String>,
    },
    /// hence.run hosted plan URL.
    Remote {
        /// The full normalized URL (always https://).
        url: String,
    },
    /// Local filesystem path.
    File {
        /// The path as provided.
        path: String,
    },
}

impl PlanLocator {
    /// Parse a CLI input string into a `PlanLocator`.
    ///
    /// Detection order:
    /// 1. `hence://` URI scheme
    /// 2. hence.run URL (with or without https://)
    /// 3. Bare BIP-39 passphrase (4 hyphen-separated BIP-39 words)
    /// 4. Local file path (fallback)
    pub fn parse(input: &str) -> Result<Self, LocatorError> {
        let input = input.trim();

        if input.is_empty() {
            return Err(LocatorError::Empty);
        }

        // 1. hence:// URI
        if input.starts_with("hence://") {
            return Self::parse_hence_uri(input);
        }

        // 2. hence.run URL
        if is_hence_run_url(input) {
            let url = normalize_hence_run_url(input);
            return Ok(PlanLocator::Remote { url });
        }

        // 3. Bare BIP-39 passphrase
        if let Some(locator) = Self::try_bare_passphrase(input) {
            return Ok(locator);
        }

        // 4. Local file path (fallback)
        Ok(PlanLocator::File {
            path: input.to_string(),
        })
    }

    /// Parse a `hence://` URI.
    ///
    /// Format: `hence://{passphrase}[?name=N&bootstrap=addr1&bootstrap=addr2]`
    ///
    /// The passphrase is the authority component: 4 hyphen-separated BIP-39 words.
    fn parse_hence_uri(input: &str) -> Result<Self, LocatorError> {
        let rest = input
            .strip_prefix("hence://")
            .unwrap_or(input);

        if rest.is_empty() {
            return Err(LocatorError::MissingPassphrase);
        }

        // Split authority from query string.
        let (authority, query_str) = match rest.find('?') {
            Some(pos) => (&rest[..pos], Some(&rest[pos + 1..])),
            None => (rest, None),
        };

        if authority.is_empty() {
            return Err(LocatorError::MissingPassphrase);
        }

        // Validate passphrase: exactly 4 hyphen-separated BIP-39 words.
        validate_passphrase(authority)?;

        // Parse query parameters.
        let params = parse_query_string(query_str.unwrap_or(""));
        let name = params.get("name").cloned();
        let bootstrap = params
            .iter()
            .filter(|(k, _)| k == "bootstrap")
            .map(|(_, v)| v.clone())
            .collect();

        Ok(PlanLocator::P2P {
            passphrase: authority.to_string(),
            name,
            bootstrap,
        })
    }

    /// Try to detect a bare BIP-39 passphrase: exactly 4 hyphen-separated words,
    /// all present in the BIP-39 English wordlist.
    fn try_bare_passphrase(input: &str) -> Option<Self> {
        let words: Vec<&str> = input.split('-').collect();
        if words.len() != 4 {
            return None;
        }
        if words.iter().all(|w| is_bip39_word(w)) {
            Some(PlanLocator::P2P {
                passphrase: input.to_string(),
                name: None,
                bootstrap: Vec::new(),
            })
        } else {
            None
        }
    }
}

impl std::fmt::Display for PlanLocator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanLocator::P2P {
                passphrase,
                name,
                bootstrap,
            } => {
                write!(f, "hence://{passphrase}")?;
                let mut has_param = false;
                if let Some(n) = name {
                    write!(f, "?name={n}")?;
                    has_param = true;
                }
                for addr in bootstrap {
                    if has_param {
                        write!(f, "&bootstrap={addr}")?;
                    } else {
                        write!(f, "?bootstrap={addr}")?;
                        has_param = true;
                    }
                }
                Ok(())
            }
            PlanLocator::Remote { url } => write!(f, "{url}"),
            PlanLocator::File { path } => write!(f, "{path}"),
        }
    }
}

// ── Error type ──────────────────────────────────────────────

/// Errors from plan locator parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocatorError {
    /// Empty input string.
    Empty,
    /// hence:// URI without a passphrase.
    MissingPassphrase,
    /// Passphrase does not have exactly 4 words.
    WrongWordCount { got: usize },
    /// A word in the passphrase is not in the BIP-39 wordlist.
    InvalidWord { word: String },
}

impl std::fmt::Display for LocatorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LocatorError::Empty => write!(f, "empty plan locator"),
            LocatorError::MissingPassphrase => {
                write!(f, "hence:// URI missing passphrase")
            }
            LocatorError::WrongWordCount { got } => {
                write!(
                    f,
                    "passphrase must be exactly 4 hyphen-separated words, got {got}"
                )
            }
            LocatorError::InvalidWord { word } => {
                write!(f, "'{word}' is not a valid BIP-39 word")
            }
        }
    }
}

impl std::error::Error for LocatorError {}

// ── Helpers ──────────────────────────────────────────────────

/// Validate a passphrase string: exactly 4 hyphen-separated BIP-39 words.
fn validate_passphrase(passphrase: &str) -> Result<(), LocatorError> {
    let words: Vec<&str> = passphrase.split('-').collect();
    if words.len() != 4 {
        return Err(LocatorError::WrongWordCount { got: words.len() });
    }
    for word in &words {
        if !is_bip39_word(word) {
            return Err(LocatorError::InvalidWord {
                word: word.to_string(),
            });
        }
    }
    Ok(())
}

/// Check if a string is a hence.run URL (with or without scheme).
fn is_hence_run_url(s: &str) -> bool {
    s.starts_with("https://hence.run/")
        || s.starts_with("http://hence.run/")
        || s.starts_with("hence.run/")
}

/// Normalize a hence.run URL to always have https:// prefix.
fn normalize_hence_run_url(s: &str) -> String {
    if s.starts_with("hence.run/") {
        format!("https://{s}")
    } else if s.starts_with("http://hence.run/") {
        format!("https://{}", &s["http://".len()..])
    } else {
        s.to_string()
    }
}

/// Parse a query string into key-value pairs.
/// Supports duplicate keys (e.g., multiple `bootstrap` params).
fn parse_query_string(query: &str) -> Vec<(String, String)> {
    if query.is_empty() {
        return Vec::new();
    }
    query
        .split('&')
        .filter_map(|pair| {
            let mut parts = pair.splitn(2, '=');
            let key = parts.next()?.to_string();
            let value = parts.next().unwrap_or("").to_string();
            if key.is_empty() {
                None
            } else {
                Some((key, percent_decode(&value)))
            }
        })
        .collect()
}

/// Basic percent-decoding for query parameter values.
fn percent_decode(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        if c == '%' {
            let hex: String = chars.by_ref().take(2).collect();
            if hex.len() == 2 {
                if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                    result.push(byte as char);
                    continue;
                }
            }
            result.push('%');
            result.push_str(&hex);
        } else if c == '+' {
            result.push(' ');
        } else {
            result.push(c);
        }
    }
    result
}

// ── Detection helper for HashMap-based query param access ────

trait QueryParams {
    fn get(&self, key: &str) -> Option<&String>;
}

impl QueryParams for Vec<(String, String)> {
    fn get(&self, key: &str) -> Option<&String> {
        self.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

// ── Passphrase generation ────────────────────────────────────

/// Generate a random 4-word BIP-39 passphrase (hyphen-separated).
pub fn generate_passphrase() -> String {
    use rand::Rng;
    let mut rng = rand::rngs::OsRng;
    let words: Vec<&str> = (0..4)
        .map(|_| {
            let idx = rng.gen_range(0..BIP39_WORDLIST.len());
            BIP39_WORDLIST[idx]
        })
        .collect();
    words.join("-")
}

// ── Integration with existing plan module ────────────────────

impl From<LocatorError> for crate::error::CliError {
    fn from(e: LocatorError) -> Self {
        crate::error::CliError::new(e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── BIP-39 wordlist ─────────────────────────────────────

    #[test]
    fn bip39_wordlist_has_2048_words() {
        assert_eq!(BIP39_WORDLIST.len(), 2048);
    }

    #[test]
    fn bip39_wordlist_is_sorted() {
        for pair in BIP39_WORDLIST.windows(2) {
            assert!(
                pair[0] < pair[1],
                "BIP-39 wordlist not sorted: '{}' >= '{}'",
                pair[0],
                pair[1]
            );
        }
    }

    #[test]
    fn bip39_lookup_known_words() {
        assert!(is_bip39_word("abandon"));
        assert!(is_bip39_word("zoo"));
        assert!(is_bip39_word("anchor"));
        assert!(is_bip39_word("satoshi"));
    }

    #[test]
    fn bip39_lookup_unknown_words() {
        assert!(!is_bip39_word("hello_world"));
        assert!(!is_bip39_word("foobar"));
        assert!(!is_bip39_word(""));
        assert!(!is_bip39_word("Bitcoin")); // case-sensitive
    }

    // ── hence:// URI parsing ────────────────────────────────

    #[test]
    fn parse_hence_uri_basic() {
        let loc = PlanLocator::parse("hence://abandon-ability-able-about").unwrap();
        assert_eq!(
            loc,
            PlanLocator::P2P {
                passphrase: "abandon-ability-able-about".into(),
                name: None,
                bootstrap: vec![],
            }
        );
    }

    #[test]
    fn parse_hence_uri_with_name() {
        let loc =
            PlanLocator::parse("hence://abandon-ability-able-about?name=my-plan").unwrap();
        assert_eq!(
            loc,
            PlanLocator::P2P {
                passphrase: "abandon-ability-able-about".into(),
                name: Some("my-plan".into()),
                bootstrap: vec![],
            }
        );
    }

    #[test]
    fn parse_hence_uri_with_bootstrap() {
        let loc = PlanLocator::parse(
            "hence://abandon-ability-able-about?bootstrap=192.168.1.1:9000",
        )
        .unwrap();
        assert_eq!(
            loc,
            PlanLocator::P2P {
                passphrase: "abandon-ability-able-about".into(),
                name: None,
                bootstrap: vec!["192.168.1.1:9000".into()],
            }
        );
    }

    #[test]
    fn parse_hence_uri_with_all_params() {
        let loc = PlanLocator::parse(
            "hence://abandon-ability-able-about?name=test&bootstrap=peer1:9000&bootstrap=peer2:9000",
        )
        .unwrap();
        assert_eq!(
            loc,
            PlanLocator::P2P {
                passphrase: "abandon-ability-able-about".into(),
                name: Some("test".into()),
                bootstrap: vec!["peer1:9000".into(), "peer2:9000".into()],
            }
        );
    }

    #[test]
    fn parse_hence_uri_missing_passphrase() {
        let err = PlanLocator::parse("hence://").unwrap_err();
        assert_eq!(err, LocatorError::MissingPassphrase);
    }

    #[test]
    fn parse_hence_uri_invalid_word() {
        let err = PlanLocator::parse("hence://foo-bar-baz-quux").unwrap_err();
        assert!(matches!(err, LocatorError::InvalidWord { .. }));
    }

    #[test]
    fn parse_hence_uri_wrong_word_count() {
        let err = PlanLocator::parse("hence://abandon-ability-able").unwrap_err();
        assert_eq!(err, LocatorError::WrongWordCount { got: 3 });
    }

    #[test]
    fn parse_hence_uri_five_words() {
        let err =
            PlanLocator::parse("hence://abandon-ability-able-about-above").unwrap_err();
        assert_eq!(err, LocatorError::WrongWordCount { got: 5 });
    }

    // ── Bare passphrase detection ───────────────────────────

    #[test]
    fn parse_bare_passphrase() {
        let loc = PlanLocator::parse("abandon-ability-able-about").unwrap();
        assert_eq!(
            loc,
            PlanLocator::P2P {
                passphrase: "abandon-ability-able-about".into(),
                name: None,
                bootstrap: vec![],
            }
        );
    }

    #[test]
    fn parse_bare_passphrase_different_words() {
        let loc = PlanLocator::parse("anchor-apple-april-arch").unwrap();
        assert_eq!(
            loc,
            PlanLocator::P2P {
                passphrase: "anchor-apple-april-arch".into(),
                name: None,
                bootstrap: vec![],
            }
        );
    }

    #[test]
    fn parse_bare_passphrase_not_bip39() {
        // "foobar" is not a BIP-39 word, so this should be a file path.
        let loc = PlanLocator::parse("foobar-ability-able-about").unwrap();
        assert_eq!(
            loc,
            PlanLocator::File {
                path: "foobar-ability-able-about".into()
            }
        );
    }

    #[test]
    fn parse_bare_passphrase_three_words_is_file() {
        let loc = PlanLocator::parse("abandon-ability-able").unwrap();
        assert_eq!(
            loc,
            PlanLocator::File {
                path: "abandon-ability-able".into()
            }
        );
    }

    #[test]
    fn bare_passphrase_equivalent_to_hence_uri() {
        let bare = PlanLocator::parse("abandon-ability-able-about").unwrap();
        let uri = PlanLocator::parse("hence://abandon-ability-able-about").unwrap();
        assert_eq!(bare, uri);
    }

    // ── hence.run URL detection ─────────────────────────────

    #[test]
    fn parse_hence_run_https() {
        let loc = PlanLocator::parse("https://hence.run/p/abc123").unwrap();
        assert_eq!(
            loc,
            PlanLocator::Remote {
                url: "https://hence.run/p/abc123".into()
            }
        );
    }

    #[test]
    fn parse_hence_run_http() {
        let loc = PlanLocator::parse("http://hence.run/p/abc123").unwrap();
        assert_eq!(
            loc,
            PlanLocator::Remote {
                url: "https://hence.run/p/abc123".into()
            }
        );
    }

    #[test]
    fn parse_hence_run_schemeless() {
        let loc = PlanLocator::parse("hence.run/p/abc123").unwrap();
        assert_eq!(
            loc,
            PlanLocator::Remote {
                url: "https://hence.run/p/abc123".into()
            }
        );
    }

    // ── Local file path detection ───────────────────────────

    #[test]
    fn parse_local_spl_file() {
        let loc = PlanLocator::parse("plan.spl").unwrap();
        assert_eq!(
            loc,
            PlanLocator::File {
                path: "plan.spl".into()
            }
        );
    }

    #[test]
    fn parse_local_absolute_path() {
        let loc = PlanLocator::parse("/tmp/my-plan.spl").unwrap();
        assert_eq!(
            loc,
            PlanLocator::File {
                path: "/tmp/my-plan.spl".into()
            }
        );
    }

    #[test]
    fn parse_local_relative_path() {
        let loc = PlanLocator::parse("./plans/project.spl").unwrap();
        assert_eq!(
            loc,
            PlanLocator::File {
                path: "./plans/project.spl".into()
            }
        );
    }

    // ── Empty / whitespace ──────────────────────────────────

    #[test]
    fn parse_empty_string() {
        let err = PlanLocator::parse("").unwrap_err();
        assert_eq!(err, LocatorError::Empty);
    }

    #[test]
    fn parse_whitespace_trimmed() {
        let loc = PlanLocator::parse("  plan.spl  ").unwrap();
        assert_eq!(
            loc,
            PlanLocator::File {
                path: "plan.spl".into()
            }
        );
    }

    // ── Display round-trip ──────────────────────────────────

    #[test]
    fn display_p2p_basic() {
        let loc = PlanLocator::P2P {
            passphrase: "abandon-ability-able-about".into(),
            name: None,
            bootstrap: vec![],
        };
        assert_eq!(loc.to_string(), "hence://abandon-ability-able-about");
    }

    #[test]
    fn display_p2p_with_params() {
        let loc = PlanLocator::P2P {
            passphrase: "abandon-ability-able-about".into(),
            name: Some("test".into()),
            bootstrap: vec!["peer1:9000".into()],
        };
        assert_eq!(
            loc.to_string(),
            "hence://abandon-ability-able-about?name=test&bootstrap=peer1:9000"
        );
    }

    #[test]
    fn display_remote() {
        let loc = PlanLocator::Remote {
            url: "https://hence.run/p/abc123".into(),
        };
        assert_eq!(loc.to_string(), "https://hence.run/p/abc123");
    }

    #[test]
    fn display_file() {
        let loc = PlanLocator::File {
            path: "plan.spl".into(),
        };
        assert_eq!(loc.to_string(), "plan.spl");
    }

    // ── Percent-decoding ────────────────────────────────────

    #[test]
    fn percent_decode_basic() {
        assert_eq!(percent_decode("hello%20world"), "hello world");
        assert_eq!(percent_decode("no+spaces"), "no spaces");
        assert_eq!(percent_decode("plain"), "plain");
    }

    // ── Edge cases ──────────────────────────────────────────

    #[test]
    fn passphrase_case_sensitive() {
        // BIP-39 words are lowercase only.
        let loc = PlanLocator::parse("Abandon-Ability-Able-About").unwrap();
        assert_eq!(
            loc,
            PlanLocator::File {
                path: "Abandon-Ability-Able-About".into()
            }
        );
    }

    #[test]
    fn hence_uri_takes_precedence_over_bare() {
        // Both would match, but hence:// is checked first and provides richer parsing.
        let loc = PlanLocator::parse("hence://abandon-ability-able-about").unwrap();
        assert!(matches!(loc, PlanLocator::P2P { .. }));
    }

    #[test]
    fn hence_run_takes_precedence_over_file() {
        let loc = PlanLocator::parse("hence.run/p/token123").unwrap();
        assert!(matches!(loc, PlanLocator::Remote { .. }));
    }

    // ── TEST-007.9: Additional plan locator URI parsing ───

    /// TEST-007.9: Multiple bootstrap parameters are all collected.
    #[test]
    fn parse_hence_uri_multiple_bootstraps() {
        let loc = PlanLocator::parse(
            "hence://abandon-ability-able-about?bootstrap=peer1:9000&bootstrap=peer2:9001&bootstrap=peer3:9002",
        )
        .unwrap();
        match loc {
            PlanLocator::P2P { bootstrap, .. } => {
                assert_eq!(bootstrap.len(), 3);
                assert_eq!(bootstrap[0], "peer1:9000");
                assert_eq!(bootstrap[1], "peer2:9001");
                assert_eq!(bootstrap[2], "peer3:9002");
            }
            _ => panic!("Expected P2P locator"),
        }
    }

    /// TEST-007.9: Percent-encoded query parameter values are decoded.
    #[test]
    fn parse_hence_uri_percent_encoded_name() {
        let loc = PlanLocator::parse(
            "hence://abandon-ability-able-about?name=my%20plan%21",
        )
        .unwrap();
        match loc {
            PlanLocator::P2P { name, .. } => {
                assert_eq!(name, Some("my plan!".into()));
            }
            _ => panic!("Expected P2P locator"),
        }
    }

    /// TEST-007.9: hence:// with empty query string (trailing ?) is valid.
    #[test]
    fn parse_hence_uri_empty_query() {
        let loc = PlanLocator::parse("hence://abandon-ability-able-about?").unwrap();
        assert_eq!(
            loc,
            PlanLocator::P2P {
                passphrase: "abandon-ability-able-about".into(),
                name: None,
                bootstrap: vec![],
            }
        );
    }

    /// TEST-007.9: File paths with extensions resembling passphrases
    /// are correctly classified as File, not P2P.
    #[test]
    fn parse_file_path_with_hyphenated_name() {
        // 4 hyphens but includes non-BIP39 word
        let loc = PlanLocator::parse("my-custom-test-plan.spl").unwrap();
        assert!(matches!(loc, PlanLocator::File { .. }));
    }

    /// TEST-007.9: hence:// URI with a single word errors with wrong count.
    #[test]
    fn parse_hence_uri_single_word() {
        let err = PlanLocator::parse("hence://abandon").unwrap_err();
        assert_eq!(err, LocatorError::WrongWordCount { got: 1 });
    }

    /// TEST-007.9: Display round-trip for P2P with multiple bootstraps.
    #[test]
    fn display_roundtrip_multiple_bootstraps() {
        let loc = PlanLocator::P2P {
            passphrase: "abandon-ability-able-about".into(),
            name: None,
            bootstrap: vec!["peer1:9000".into(), "peer2:9001".into()],
        };
        let s = loc.to_string();
        assert_eq!(
            s,
            "hence://abandon-ability-able-about?bootstrap=peer1:9000&bootstrap=peer2:9001"
        );
    }

    /// TEST-007.9: hence.run with various path formats.
    #[test]
    fn parse_hence_run_various_paths() {
        // Standard /p/ path
        let loc = PlanLocator::parse("https://hence.run/p/mytoken").unwrap();
        assert_eq!(
            loc,
            PlanLocator::Remote {
                url: "https://hence.run/p/mytoken".into()
            }
        );

        // Nested path
        let loc = PlanLocator::parse("hence.run/api/v1/plans").unwrap();
        assert_eq!(
            loc,
            PlanLocator::Remote {
                url: "https://hence.run/api/v1/plans".into()
            }
        );
    }

    /// TEST-007.9: Generated passphrase parses as valid P2P locator.
    #[test]
    fn generated_passphrase_parses_as_p2p() {
        let passphrase = generate_passphrase();
        let loc = PlanLocator::parse(&passphrase).unwrap();
        assert!(
            matches!(loc, PlanLocator::P2P { .. }),
            "Generated passphrase '{passphrase}' should parse as P2P"
        );
    }

    /// TEST-007.9: Generated passphrase has exactly 4 BIP-39 words.
    #[test]
    fn generated_passphrase_format() {
        for _ in 0..10 {
            let passphrase = generate_passphrase();
            let words: Vec<&str> = passphrase.split('-').collect();
            assert_eq!(words.len(), 4, "Passphrase '{passphrase}' should have 4 words");
            for word in &words {
                assert!(
                    is_bip39_word(word),
                    "Word '{word}' in passphrase '{passphrase}' is not BIP-39"
                );
            }
        }
    }

    /// TEST-007.9: Whitespace-only input is an error.
    #[test]
    fn parse_whitespace_only() {
        let err = PlanLocator::parse("   ").unwrap_err();
        assert_eq!(err, LocatorError::Empty);
    }

    /// TEST-007.9: hence:// with query params but missing passphrase.
    #[test]
    fn parse_hence_uri_query_no_passphrase() {
        let err = PlanLocator::parse("hence://?name=test").unwrap_err();
        assert_eq!(err, LocatorError::MissingPassphrase);
    }

    /// TEST-007.9: Error messages are descriptive.
    #[test]
    fn locator_error_display() {
        assert_eq!(LocatorError::Empty.to_string(), "empty plan locator");
        assert_eq!(
            LocatorError::MissingPassphrase.to_string(),
            "hence:// URI missing passphrase"
        );
        assert_eq!(
            LocatorError::WrongWordCount { got: 3 }.to_string(),
            "passphrase must be exactly 4 hyphen-separated words, got 3"
        );
        assert_eq!(
            LocatorError::InvalidWord { word: "xyz".into() }.to_string(),
            "'xyz' is not a valid BIP-39 word"
        );
    }
}
