//! Stand-in until the art branch lands.
pub struct Def { pub name: &'static str, pub cost: i64, pub ground: bool, pub size: (i32, i32), pub variants: &'static [&'static str], pub text: bool, pub desc: &'static str }
pub static PIECES: &[Def] = &[
    Def { name: "soil", cost: 80, ground: true, size: (1, 1), variants: &[], text: false, desc: "tilled soil bed; token seeds grow crops in it" },
    Def { name: "path", cost: 40, ground: true, size: (1, 1), variants: &[], text: false, desc: "gravel path with stepping stones" },
    Def { name: "cobble", cost: 80, ground: true, size: (1, 1), variants: &[], text: false, desc: "cobblestone paving" },
    Def { name: "water", cost: 120, ground: true, size: (1, 1), variants: &[], text: false, desc: "pond water; neighbouring tiles join into one pond" },
    Def { name: "flowers", cost: 80, ground: true, size: (1, 1), variants: &["pink","white","purple","yellow","blue","red","mixed"], text: false, desc: "a dense flower bed" },
    Def { name: "clover", cost: 40, ground: true, size: (1, 1), variants: &[], text: false, desc: "a lush patch of clover" },
    Def { name: "bush", cost: 120, ground: false, size: (1, 1), variants: &["green","berry","flowering"], text: false, desc: "a round leafy bush" },
    Def { name: "tree", cost: 320, ground: false, size: (1, 1), variants: &["oak","pine","blossom","fruit"], text: false, desc: "a tree" },
    Def { name: "rock", cost: 40, ground: false, size: (1, 1), variants: &["small","mossy"], text: false, desc: "a rock" },
    Def { name: "mushrooms", cost: 40, ground: false, size: (1, 1), variants: &["red","brown"], text: false, desc: "a little cluster of mushrooms" },
    Def { name: "fence", cost: 40, ground: false, size: (1, 1), variants: &[], text: false, desc: "post-and-rail fence; joins up with neighbouring fence tiles" },
    Def { name: "lantern", cost: 200, ground: false, size: (1, 1), variants: &[], text: false, desc: "a lantern on a post" },
    Def { name: "bench", cost: 200, ground: false, size: (2, 1), variants: &[], text: false, desc: "a wooden garden bench (2 tiles wide)" },
    Def { name: "sign", cost: 120, ground: false, size: (1, 1), variants: &[], text: true, desc: "a wooden sign that shows a short text" },
    Def { name: "birdhouse", cost: 200, ground: false, size: (1, 1), variants: &[], text: false, desc: "a birdhouse on a pole" },
    Def { name: "scarecrow", cost: 200, ground: false, size: (1, 1), variants: &[], text: false, desc: "a friendly scarecrow" },
    Def { name: "beehive", cost: 240, ground: false, size: (1, 1), variants: &[], text: false, desc: "a straw beehive with bees buzzing about" },
    Def { name: "arch", cost: 320, ground: false, size: (1, 1), variants: &[], text: false, desc: "a rose arch" },
    Def { name: "shed", cost: 1000, ground: false, size: (2, 2), variants: &["terracotta","matcha","strawberry","ube","mango","soda","vanilla","sesame"], text: false, desc: "a tiny garden shed (2x2 tiles); variant = roof colour" },
    Def { name: "pumpkin", cost: 80, ground: false, size: (1, 1), variants: &[], text: false, desc: "a big decorative pumpkin" },
    Def { name: "well", cost: 480, ground: false, size: (1, 1), variants: &[], text: false, desc: "a little stone well" },
    Def { name: "campfire", cost: 160, ground: false, size: (1, 1), variants: &[], text: false, desc: "a crackling campfire" },
    Def { name: "windchime", cost: 120, ground: false, size: (1, 1), variants: &[], text: false, desc: "a wind chime hanging from a little post" },
];
pub fn def(name: &str) -> Option<&'static Def> { PIECES.iter().find(|d| d.name == name) }
