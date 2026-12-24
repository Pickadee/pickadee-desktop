// The life list in mock mode (plan life-list): a world of 28,406 listed species, generated around
// the ones the mock has photographed and the most observed ones of its countries, and the lists of
// China, France, Hong Kong, Indonesia, Japan and Tanzania. The same rules as pickadee-engine's
// lifelist.rs: a sighting counts in its event's country; known is the list plus the seen ones not
// on it; Left to see is the list minus what was seen there. `?scenario=dex-empty` has no species
// yet, `?scenario=dex-error` no country lists.
// The packs too: `PACKS` has the families the mock's species are in.
// The species guide (plan species-guide), with the engine's rules (lifelist.rs, notes.rs): each
// detail's How to tell it in its scope (the seed's notes and groups, in mockguide.ts, else related
// species), About from Wikipedia after a moment (`?scenario=notes-offline`: no internet and nothing
// kept; `?scenario=notes-loading`: no answer).

import type {
  About,
  DexDetail,
  DexGroup,
  DexPack,
  DexPackCards,
  DexPage,
  DexQuery,
  DexRow,
  DexSighting,
  GroupView,
  GuideView,
  LifeSummary,
  MemberView,
  Place,
  SpeciesNames,
  Tally,
} from "./api";
import { GROUPS, NOTES, WHERE_NAMES, WIKI, wiki, type MockGroup } from "./mockguide";
/** The groups in field-guide order (as api.ts has them; not imported, as api.ts imports the mock). */
const DEX_GROUPS: DexGroup[] = ["birds", "mammals", "reptiles", "amphibians", "dragonflies", "other"];

const scenario = new URLSearchParams(location.search).get("scenario") ?? "";

const COUNTRIES: Record<string, string> = { CN: "China", FR: "France", HK: "Hong Kong", ID: "Indonesia", JP: "Japan", TZ: "Tanzania" };

/** The mock's events and their countries; "" is none. Nothing was seen in Japan: the life list leaves it out. */
const EVENTS: { id: number; name: string; day: string; code: string }[] = [
  { id: 1, name: "Mangrove egrets", day: "2026-05-23", code: "CN" },
  { id: 2, name: "Kingfisher", day: "2026-09-25", code: "FR" },
  { id: 3, name: "Dragonflies and egrets", day: "2026-08-15", code: "ID" },
  { id: 4, name: "Safari", day: "2026-02-19", code: "TZ" },
  { id: 5, name: "Little grebe", day: "2026-02-14", code: "CN" },
  { id: 6, name: "Black swans", day: "2026-01-11", code: "" },
  { id: 7, name: "Winter in Japan", day: "2026-01-04", code: "JP" },
];
const eventOf = (id: number) => EVENTS.find((e) => e.id === id)!;

const CLASS: Record<DexGroup, string> = {
  birds: "Aves",
  mammals: "Mammalia",
  reptiles: "Squamata",
  amphibians: "Amphibia",
  dragonflies: "Insecta",
  other: "",
};

interface MockSighting extends DexSighting {
  code: string;
}

interface Sp {
  key: string;
  name: string;
  scientific: string | null;
  family: string | null;
  order: string | null;
  group: DexGroup;
  names: SpeciesNames | null;
  /** Field-guide position (group, then taxa order); null for a keyword that matches no taxon. */
  order_: number;
  /** World number; null when no list has it. */
  number: number | null;
  worldObs: number;
  /** The family for its pack: its own, or the one a generated name says ("warbler"). */
  packFamily: string | null;
  /** Per country: its number there and its observations. */
  lists: Map<string, { num: number; obs: number }>;
  sightings: MockSighting[];
}

const n = (fr: string | null, zh: string | null, pinyin: string | null): SpeciesNames => ({ fr, zh, pinyin });

/** [name, scientific, family, order, group, names, observations per country, sightings: [event, photos, keepers, best stars, engine only]]. */
type Curated = [string, string | null, string | null, string | null, DexGroup, SpeciesNames | null, Record<string, number>, [number, number, number, number, boolean?][]];

const CURATED: Curated[] = [
  ["Black kite", "Milvus migrans", "Accipitridae", "Accipitriformes", "birds", n("Milan noir", "黑鸢", "hēi yuān"), { CN: 2140, FR: 4120, TZ: 1050, HK: 1830, JP: 2300 }, [[1, 36, 4, 3], [5, 6, 0, 0]]],
  ["Great egret", "Ardea alba", "Ardeidae", "Pelecaniformes", "birds", n("Grande Aigrette", "大白鹭", "dà bái lù"), { CN: 3900, FR: 9800, ID: 1200, TZ: 1500, HK: 2900, JP: 3100 }, [[1, 40, 6, 4], [3, 8, 1, 2]]],
  ["Little egret", "Egretta garzetta", "Ardeidae", "Pelecaniformes", "birds", n("Aigrette garzette", "白鹭", "bái lù"), { CN: 4800, FR: 12400, ID: 900, TZ: 600, HK: 3500, JP: 2700 }, [[1, 12, 3, 5], [2, 3, 1, 3]]],
  ["Chinese egret", "Egretta eulophotes", "Ardeidae", "Pelecaniformes", "birds", n("Aigrette de Chine", "黄嘴白鹭", "huáng zuǐ bái lù"), { CN: 310, HK: 420, ID: 40, JP: 90 }, [[1, 5, 1, 3]]],
  ["Dimorphic egret", "Egretta dimorpha", "Ardeidae", "Pelecaniformes", "birds", n("Aigrette dimorphe", null, null), {}, [[3, 2, 0, 0]]],
  ["Common kingfisher", "Alcedo atthis", "Alcedinidae", "Coraciiformes", "birds", n("Martin-pêcheur d'Europe", "普通翠鸟", "pǔ tōng cuì niǎo"), { FR: 6200, CN: 2100, HK: 1100, JP: 2600, ID: 300 }, [[2, 3, 2, 5], [5, 1, 0, 0]]],
  ["Grey heron", "Ardea cinerea", "Ardeidae", "Pelecaniformes", "birds", n("Héron cendré", "苍鹭", "cāng lù"), { FR: 16895, CN: 3000, TZ: 700, HK: 1500, JP: 4000, ID: 150 }, [[2, 2, 1, 2]]],
  ["Eurasian coot", "Fulica atra", "Rallidae", "Gruiformes", "birds", n("Foulque macroule", "白骨顶", "bái gǔ dǐng"), { FR: 8200, CN: 1800, JP: 1400, HK: 200 }, [[2, 2, 0, 0]]],
  ["Little grebe", "Tachybaptus ruficollis", "Podicipedidae", "Podicipediformes", "birds", n("Grèbe castagneux", "小䴙䴘", "xiǎo pì tī"), { CN: 2600, FR: 5100, HK: 1900, JP: 2000, TZ: 300, ID: 120 }, [[5, 1, 1, 4]]],
  ["Oriental magpie-robin", "Copsychus saularis", "Muscicapidae", "Passeriformes", "birds", n("Shama dayal", "鹊鸲", "què qú"), { CN: 3300, HK: 4100, ID: 800 }, [[1, 1, 0, 0]]],
  ["Speke's weaver", "Ploceus spekei", "Ploceidae", "Passeriformes", "birds", n("Tisserin de Speke", "斯氏织雀", "sī shì zhī què"), { TZ: 1900 }, [[4, 4, 2, 3]]],
  ["Superb starling", "Lamprotornis superbus", "Sturnidae", "Passeriformes", "birds", n("Choucador superbe", "栗头丽椋鸟", "lì tóu lì liáng niǎo"), { TZ: 3400 }, [[4, 1, 1, 2]]],
  ["Secretarybird", "Sagittarius serpentarius", "Sagittariidae", "Accipitriformes", "birds", n("Messager sagittaire", "蛇鹫", "shé jiù"), { TZ: 520 }, [[4, 1, 0, 0, true]]],
  ["Greater flamingo", "Phoenicopterus roseus", "Phoenicopteridae", "Phoenicopteriformes", "birds", n("Flamant rose", "大红鹳", "dà hóng guàn"), { TZ: 1200, FR: 7900 }, [[4, 1, 0, 0]]],
  ["Black-winged stilt", "Himantopus himantopus", "Recurvirostridae", "Charadriiformes", "birds", n("Échasse blanche", "黑翅长脚鹬", "hēi chì cháng jiǎo yù"), { FR: 4400, CN: 1500, HK: 1000, TZ: 800, ID: 200, JP: 300 }, [[2, 1, 1, 3]]],
  ["Black swan", "Cygnus atratus", "Anatidae", "Anseriformes", "birds", n("Cygne noir", "黑天鹅", "hēi tiān é"), {}, [[6, 3, 1, 2]]],
  ["Lion", "Panthera leo", "Felidae", "Carnivora", "mammals", n("Lion", "狮", "shī"), { TZ: 4600 }, [[4, 6, 2, 4]]],
  ["Leopard", "Panthera pardus", "Felidae", "Carnivora", "mammals", n("Léopard", "豹", "bào"), { TZ: 2100, CN: 40, ID: 20 }, [[4, 2, 1, 5]]],
  ["African elephant", "Loxodonta africana", "Elephantidae", "Proboscidea", "mammals", n("Éléphant de savane d'Afrique", "非洲草原象", "fēi zhōu cǎo yuán xiàng"), { TZ: 5200 }, [[4, 2, 1, 3]]],
  ["Common hippopotamus", "Hippopotamus amphibius", "Hippopotamidae", "Artiodactyla", "mammals", n("Hippopotame amphibie", "河马", "hé mǎ"), { TZ: 2300 }, [[4, 1, 0, 0]]],
  ["Komodo dragon", "Varanus komodoensis", "Varanidae", "Squamata", "reptiles", n("Dragon de Komodo", "科莫多巨蜥", "kē mò duō jù xī"), { ID: 1900 }, [[3, 1, 1, 5]]],
  ["Asian common toad", "Duttaphrynus melanostictus", "Bufonidae", "Anura", "amphibians", n(null, "黑眶蟾蜍", "hēi kuàng chán chú"), { CN: 1700, HK: 900, ID: 600 }, [[1, 1, 0, 0]]],
  ["Neurothemis terminata", "Neurothemis terminata", "Libellulidae", "Odonata", "dragonflies", null, { ID: 300, CN: 120 }, [[3, 4, 1, 2]]],
  ["Crimson marsh glider", "Trithemis aurora", "Libellulidae", "Odonata", "dragonflies", n(null, "晓褐蜻", "xiǎo hè qīng"), { CN: 600, HK: 700, ID: 250 }, [[1, 2, 1, 3]]],
  // Typed by hand: no taxon has this name.
  ["Pond heron sp.", null, null, null, "other", null, {}, [[1, 1, 0, 0]]],
  // Not seen: the most observed of the countries.
  ["Common wall lizard", "Podarcis muralis", "Lacertidae", "Squamata", "reptiles", n("Lézard des murailles", "壁蜥", "bì xī"), { FR: 29368 }, []],
  ["Mallard", "Anas platyrhynchos", "Anatidae", "Anseriformes", "birds", n("Canard colvert", "绿头鸭", "lǜ tóu yā"), { FR: 18446, CN: 2900, HK: 400, JP: 5000 }, []],
  ["European robin", "Erithacus rubecula", "Muscicapidae", "Passeriformes", "birds", n("Rougegorge familier", "欧亚鸲", "ōu yà qú"), { FR: 16815, JP: 30 }, []],
  ["Common chaffinch", "Fringilla coelebs", "Fringillidae", "Passeriformes", "birds", n("Pinson des arbres", "苍头燕雀", "cāng tóu yàn què"), { FR: 15312 }, []],
  ["Eurasian blue tit", "Cyanistes caeruleus", "Paridae", "Passeriformes", "birds", n("Mésange bleue", "青山雀", "qīng shān què"), { FR: 14900 }, []],
  ["Mute swan", "Cygnus olor", "Anatidae", "Anseriformes", "birds", n("Cygne tuberculé", "疣鼻天鹅", "yóu bí tiān é"), { FR: 13200, JP: 900 }, []],
  ["Plains zebra", "Equus quagga", "Equidae", "Perissodactyla", "mammals", n("Zèbre des plaines", "斑马", "bān mǎ"), { TZ: 6900 }, []],
  ["Impala", "Aepyceros melampus", "Bovidae", "Artiodactyla", "mammals", n("Impala", "黑斑羚", "hēi bān líng"), { TZ: 6100 }, []],
  ["Giraffe", "Giraffa camelopardalis", "Giraffidae", "Artiodactyla", "mammals", n("Girafe", "长颈鹿", "cháng jǐng lù"), { TZ: 5800 }, []],
  ["Lilac-breasted roller", "Coracias caudatus", "Coraciidae", "Coraciiformes", "birds", n("Rollier à longs brins", "紫胸佛法僧", "zǐ xiōng fó fǎ sēng"), { TZ: 5000 }, []],
  ["Eurasian tree sparrow", "Passer montanus", "Passeridae", "Passeriformes", "birds", n("Moineau friquet", "麻雀", "má què"), { CN: 9800, JP: 4400, HK: 2100, FR: 2600, ID: 900 }, []],
  ["Light-vented bulbul", "Pycnonotus sinensis", "Pycnonotidae", "Passeriformes", "birds", n("Bulbul de Chine", "白头鹎", "bái tóu bēi"), { CN: 8700, HK: 3900, JP: 200 }, []],
  ["Spotted dove", "Spilopelia chinensis", "Columbidae", "Columbiformes", "birds", n("Tourterelle à collier", "珠颈斑鸠", "zhū jǐng bān jiū"), { CN: 8100, HK: 4400, ID: 1300 }, []],
  ["Red-whiskered bulbul", "Pycnonotus jocosus", "Pycnonotidae", "Passeriformes", "birds", n("Bulbul orphée", "红耳鹎", "hóng ěr bēi"), { CN: 4800, HK: 5200, ID: 300 }, []],
  ["Collared kingfisher", "Todiramphus chloris", "Alcedinidae", "Coraciiformes", "birds", n("Martin-chasseur à collier blanc", "白领翡翠", "bái lǐng fěi cuì"), { ID: 2300, CN: 60, HK: 30 }, []],
  ["Water monitor", "Varanus salvator", "Varanidae", "Squamata", "reptiles", n("Varan malais", "圆鼻巨蜥", "yuán bí jù xī"), { ID: 2100, CN: 90 }, []],
  ["Sooty-headed bulbul", "Pycnonotus aurigaster", "Pycnonotidae", "Passeriformes", "birds", n("Bulbul cul-d'or", "白喉红臀鹎", "bái hóu hóng tún bēi"), { ID: 1950, CN: 700, HK: 300 }, []],
  ["Large-billed crow", "Corvus macrorhynchos", "Corvidae", "Passeriformes", "birds", n("Corbeau à gros bec", "大嘴乌鸦", "dà zuǐ wū yā"), { JP: 6000, CN: 1200, HK: 800, ID: 200 }, []],
  ["Brown-eared bulbul", "Hypsipetes amaurotis", "Pycnonotidae", "Passeriformes", "birds", n("Bulbul à oreillons bruns", "栗耳短脚鹎", "lì ěr duǎn jiǎo bēi"), { JP: 5500 }, []],
  ["Red-crowned crane", "Grus japonensis", "Gruidae", "Gruiformes", "birds", n("Grue du Japon", "丹顶鹤", "dān dǐng hè"), { JP: 3300, CN: 400 }, []],
  // The species guide (plan species-guide): the seed's look-alikes, the raptors related to the Black
  // kite in China, and other birds of France and China. Their
  // observations are the country lists' (the cattle egrets', the Intermediate egret's and the Crested
  // goshawk's are made up: their records are filed under other names, so no list has them).
  ["Red kite", "Milvus milvus", "Accipitridae", "Accipitriformes", "birds", n("Milan royal", "赤鸢", "chì yuān"), { FR: 4786 }, []],
  ["Common buzzard", "Buteo buteo", "Accipitridae", "Accipitriformes", "birds", n("Buse variable", "欧亚鵟", "ōu yà kuáng"), { FR: 12586, CN: 7, TZ: 59 }, []],
  ["Eastern buzzard", "Buteo japonicus", "Accipitridae", "Accipitriformes", "birds", n("Buse du Japon", "普通鵟", "pǔ tōng kuáng"), { CN: 1208, HK: 553, JP: 1232 }, []],
  ["Booted eagle", "Hieraaetus pennatus", "Accipitridae", "Accipitriformes", "birds", n("Aigle botté", "靴隼雕", "xuē sǔn diāo"), { FR: 572, CN: 135, ID: 1, TZ: 8 }, []],
  ["Western marsh harrier", "Circus aeruginosus", "Accipitridae", "Accipitriformes", "birds", n("Busard des roseaux", "白头鹞", "bái tóu yào"), { FR: 3055, CN: 19, TZ: 24 }, []],
  ["Black-winged kite", "Elanus caeruleus", "Accipitridae", "Accipitriformes", "birds", n("Élanion blanc", "黑翅鸢", "hēi chì yuān"), { CN: 867, FR: 761, HK: 209, ID: 239, JP: 27, TZ: 356 }, []],
  ["Crested serpent eagle", "Spilornis cheela", "Accipitridae", "Accipitriformes", "birds", n("Serpentaire bacha", "蛇雕", "shé diāo"), { CN: 448, HK: 593, ID: 625, JP: 223 }, []],
  ["Crested goshawk", "Accipiter trivirgatus", "Accipitridae", "Accipitriformes", "birds", n("Autour huppé", "凤头鹰", "fèng tóu yīng"), { CN: 1100, HK: 900, ID: 300 }, []],
  ["Intermediate egret", "Egretta intermedia", "Ardeidae", "Pelecaniformes", "birds", n("Héron intermédiaire", "中白鹭", "zhōng bái lù"), { CN: 1300, HK: 1500, JP: 2100, ID: 500 }, []],
  ["Western cattle egret", "Bubulcus ibis", "Ardeidae", "Pelecaniformes", "birds", n("Héron garde-bœufs", null, null), { FR: 3800, TZ: 1400 }, []],
  ["Eastern cattle egret", "Bubulcus coromandus", "Ardeidae", "Pelecaniformes", "birds", n(null, "牛背鹭", "niú bèi lù"), { CN: 2600, HK: 2100, JP: 1800, ID: 900 }, []],
  ["Black-crowned night heron", "Nycticorax nycticorax", "Ardeidae", "Pelecaniformes", "birds", n("Bihoreau gris", "夜鹭", "yè lù"), { FR: 1896, CN: 6004, HK: 3831, ID: 620, JP: 911, TZ: 125 }, []],
  ["Chinese pond heron", "Ardeola bacchus", "Ardeidae", "Pelecaniformes", "birds", n("Crabier chinois", "池鹭", "chí lù"), { CN: 3474, HK: 2920, ID: 7, JP: 41 }, []],
  ["White stork", "Ciconia ciconia", "Ciconiidae", "Ciconiiformes", "birds", n("Cigogne blanche", "白鹳", "bái guàn"), { FR: 6361, TZ: 208 }, []],
  ["Eurasian spoonbill", "Platalea leucorodia", "Threskiornithidae", "Pelecaniformes", "birds", n("Spatule blanche", "白琵鹭", "bái pí lù"), { FR: 2489, CN: 716, HK: 210, JP: 106 }, []],
  ["Common crane", "Grus grus", "Gruidae", "Gruiformes", "birds", n("Grue cendrée", "灰鹤", "huī hè"), { FR: 2738, CN: 386, JP: 37 }, []],
  ["Eurasian teal", "Anas crecca", "Anatidae", "Anseriformes", "birds", n("Sarcelle d’hiver", "绿翅鸭", "lǜ chì yā"), { FR: 2970, CN: 1368, HK: 906, JP: 3829 }, []],
  ["Northern pintail", "Anas acuta", "Anatidae", "Anseriformes", "birds", n("Canard pilet", "针尾鸭", "zhēn wěi yā"), { FR: 841, CN: 491, HK: 367, ID: 1, JP: 1726, TZ: 1 }, []],
  ["Northern shoveler", "Spatula clypeata", "Anatidae", "Anseriformes", "birds", n("Canard souchet", "琵嘴鸭", "pí zuǐ yā"), { FR: 2258, CN: 695, HK: 1266, JP: 1497, TZ: 30 }, []],
  ["Common shelduck", "Tadorna tadorna", "Anatidae", "Anseriformes", "birds", n("Tadorne de Belon", "翘鼻麻鸭", "qiào bí má yā"), { FR: 4471, CN: 341, HK: 24, JP: 85 }, []],
  ["Eurasian wigeon", "Mareca penelope", "Anatidae", "Anseriformes", "birds", n("Canard siffleur", "赤颈鸭", "chì jǐng yā"), { FR: 970, CN: 951, HK: 544, JP: 3494 }, []],
  ["Gadwall", "Mareca strepera", "Anatidae", "Anseriformes", "birds", n("Canard chipeau", "赤膀鸭", "chì bǎng yā"), { FR: 1527, CN: 687, HK: 13, JP: 989 }, []],
  ["Greylag goose", "Anser anser", "Anatidae", "Anseriformes", "birds", n("Oie cendrée", "灰雁", "huī yàn"), { FR: 2555, CN: 514, HK: 9, JP: 11, TZ: 7 }, []],
  ["Black-tailed godwit", "Limosa limosa", "Scolopacidae", "Charadriiformes", "birds", n("Barge à queue noire", "黑尾塍鹬", "hēi wěi chéng yù"), { FR: 1615, CN: 440, HK: 208, ID: 36, JP: 65, TZ: 12 }, []],
  ["Eurasian curlew", "Numenius arquata", "Scolopacidae", "Charadriiformes", "birds", n("Courlis cendré", "白腰杓鹬", "bái yāo biāo yù"), { FR: 1910, CN: 346, HK: 230, ID: 41, JP: 64, TZ: 7 }, []],
  ["Common redshank", "Tringa totanus", "Scolopacidae", "Charadriiformes", "birds", n("Chevalier gambette", "红脚鹬", "hóng jiǎo yù"), { FR: 2326, CN: 688, HK: 579, ID: 108, JP: 129 }, []],
  ["Common greenshank", "Tringa nebularia", "Scolopacidae", "Charadriiformes", "birds", n("Chevalier aboyeur", "青脚鹬", "qīng jiǎo yù"), { FR: 1402, CN: 1467, HK: 1398, ID: 116, JP: 375, TZ: 265 }, []],
  ["Dunlin", "Calidris alpina", "Scolopacidae", "Charadriiformes", "birds", n("Bécasseau variable", "黑腹滨鹬", "hēi fù bīn yù"), { FR: 2084, CN: 597, HK: 49, JP: 394 }, []],
  ["Grey plover", "Pluvialis squatarola", "Charadriidae", "Charadriiformes", "birds", n("Pluvier argenté", "灰斑鸻", "huī bān héng"), { FR: 1245, CN: 373, HK: 229, ID: 42, JP: 273, TZ: 96 }, []],
  ["Pied avocet", "Recurvirostra avosetta", "Recurvirostridae", "Charadriiformes", "birds", n("Avocette élégante", "反嘴鹬", "fǎn zuǐ yù"), { FR: 3119, CN: 1116, HK: 1070, JP: 62, TZ: 225 }, []],
  ["Black-headed gull", "Chroicocephalus ridibundus", "Laridae", "Charadriiformes", "birds", n("Mouette rieuse", "红嘴鸥", "hóng zuǐ ōu"), { FR: 13840, CN: 2144, HK: 365, ID: 1, JP: 1746, TZ: 2 }, []],
  ["Yellow-legged gull", "Larus michahellis", "Laridae", "Charadriiformes", "birds", n("Goéland leucophée", "黄腿银鸥", "huáng tuǐ yín ōu"), { FR: 7765 }, []],
  ["Great cormorant", "Phalacrocorax carbo", "Phalacrocoracidae", "Suliformes", "birds", n("Grand Cormoran", "普通鸬鹚", "pǔ tōng lú cí"), { FR: 12647, CN: 2243, HK: 1476, JP: 5314, TZ: 131 }, []],
  ["Great crested grebe", "Podiceps cristatus", "Podicipedidae", "Podicipediformes", "birds", n("Grèbe huppé", "凤头䴙䴘", "fèng tóu pì tī"), { FR: 6913, CN: 2142, HK: 90, JP: 1134 }, []],
  ["Common gallinule", "Gallinula chloropus", "Rallidae", "Gruiformes", "birds", n("Gallinule poule-d’eau", "黑水鸡", "hēi shuǐ jī"), { FR: 9567, CN: 5105, HK: 921, ID: 301, JP: 831, TZ: 154 }, []],
  ["White-breasted waterhen", "Amaurornis phoenicurus", "Rallidae", "Gruiformes", "birds", n("Râle à poitrine blanche", "白胸苦恶鸟", "bái xiōng kǔ è niǎo"), { CN: 840, HK: 1463, ID: 1031, JP: 130 }, []],
  ["Common wood pigeon", "Columba palumbus", "Columbidae", "Columbiformes", "birds", n("Pigeon ramier", "斑尾林鸽", "bān wěi lín gē"), { FR: 12467, CN: 9 }, []],
  ["White-throated kingfisher", "Halcyon smyrnensis", "Alcedinidae", "Coraciiformes", "birds", n("Martin-chasseur de Smyrne", "白胸翡翠", "bái xiōng fěi cuì"), { CN: 839, HK: 1325, ID: 283 }, []],
  ["European stonechat", "Saxicola rubicola", "Muscicapidae", "Passeriformes", "birds", n("Tarier pâtre", "欧石䳭", "ōu shí jí"), { FR: 7489 }, []],
  ["Cetti's warbler", "Cettia cetti", "Cettiidae", "Passeriformes", "birds", n("Bouscarle de Cetti", "宽尾树莺", "kuān wěi shù yīng"), { FR: 859, CN: 2 }, []],
  ["White wagtail", "Motacilla alba", "Motacillidae", "Passeriformes", "birds", n("Bergeronnette grise", "白鹡鸰", "bái jí líng"), { FR: 9128, CN: 6509, HK: 2879, ID: 3, JP: 7705 }, []],
  ["Crested myna", "Acridotheres cristatellus", "Sturnidae", "Passeriformes", "birds", n("Martin huppé", "八哥", "bā gē"), { CN: 3310, HK: 2605, ID: 2, JP: 81 }, []],
  ["Black-collared starling", "Gracupica nigricollis", "Sturnidae", "Passeriformes", "birds", n("Étourneau à cou noir", "黑领椋鸟", "hēi lǐng liáng niǎo"), { CN: 1581, HK: 6261 }, []],
  ["Swinhoe's white-eye", "Zosterops simplex", "Zosteropidae", "Passeriformes", "birds", n("Zostérops de Swinhoe", "暗绿绣眼鸟", "àn lǜ xiù yǎn niǎo"), { CN: 2006, HK: 2184, ID: 9 }, []],
  ["Common tailorbird", "Orthotomus sutorius", "Cisticolidae", "Passeriformes", "birds", n("Couturière à longue queue", "长尾缝叶莺", "cháng wěi fèng yè yīng"), { CN: 1113, HK: 2201, ID: 344 }, []],
  ["Plain prinia", "Prinia inornata", "Cisticolidae", "Passeriformes", "birds", n("Prinia simple", "纯色山鹪莺", "chún sè shān jiāo yīng"), { CN: 1493, HK: 1304, ID: 276 }, []],
  ["Long-tailed shrike", "Lanius schach", "Laniidae", "Passeriformes", "birds", n("Pie-grièche schach", "棕背伯劳", "zōng bèi bó láo"), { CN: 5000, HK: 1313, ID: 718, JP: 4 }, []],
  ["Black drongo", "Dicrurus macrocercus", "Dicruridae", "Passeriformes", "birds", n("Drongo royal", "黑卷尾", "hēi juǎn wěi"), { CN: 929, HK: 726, ID: 63, JP: 9 }, []],
  ["Coypu", "Myocastor coypus", "Myocastoridae", "Rodentia", "mammals", n("Ragondin", "海狸鼠", "hǎi lí shǔ"), { FR: 7049, CN: 47, JP: 449 }, []],
  ["Wild boar", "Sus scrofa", "Suidae", "Artiodactyla", "mammals", n("Sanglier", "野猪", "yě zhū"), { FR: 3329, CN: 335, HK: 1807, ID: 252, JP: 665 }, []],
  ["Roe deer", "Capreolus capreolus", "Cervidae", "Artiodactyla", "mammals", n("Chevreuil européen", "西方狍", "xī fāng páo"), { FR: 8090 }, []],
  ["Pallas's squirrel", "Callosciurus erythraeus", "Sciuridae", "Rodentia", "mammals", n("Écureuil à ventre rouge", "赤腹松鼠", "chì fù sōng shǔ"), { CN: 1979, FR: 152, HK: 1550, JP: 353 }, []],
  ["Oriental leaf-toed gecko", "Hemidactylus bowringii", "Gekkonidae", "Squamata", "reptiles", n(null, "原尾蜥虎", "yuán wěi xī hǔ"), { CN: 645, HK: 1483 }, []],
];

/** Each country's list size per group (birds, mammals, reptiles, amphibians, dragonflies). */
const LIST_SIZES: Record<string, number[]> = {
  CN: [1450, 450, 250, 200, 144],
  FR: [548, 121, 60, 40, 92],
  HK: [520, 60, 80, 25, 74],
  ID: [1600, 450, 400, 150, 142],
  JP: [600, 110, 60, 50, 80],
  TZ: [1100, 230, 60, 20, 39],
};
/** The world's listed species per group: 28,406 in all, as in the taxa file. */
const WORLD_SIZES = [10600, 4500, 7100, 3900, 2306];

const WORDS: Record<string, [string[], string[]]> = {
  birds: [
    ["Common", "Little", "Great", "Eurasian", "Oriental", "African", "Western", "Eastern", "Northern", "Spotted", "Streaked", "Black-headed", "White-throated", "Red-billed", "Yellow-rumped", "Grey-backed", "Rufous", "Olive", "Chestnut-bellied", "Pale", "Dusky", "Plain", "Mountain", "Forest", "Marsh", "Rock", "Island", "Lesser", "Long-tailed", "Crested", "Golden", "Slaty", "Ashy", "Collared", "Masked", "Brown", "Javan", "Sulawesi", "Bornean", "Cape"],
    ["warbler", "plover", "sandpiper", "tern", "gull", "owl", "woodpecker", "bunting", "finch", "pipit", "swift", "lark", "babbler", "flycatcher", "rail", "crake", "dove", "parrot", "sunbird", "white-eye", "shrike", "thrush", "wren", "tit", "cuckoo", "nightjar", "hawk", "falcon", "bulbul", "myna", "weaver", "waxbill", "barbet", "drongo", "oriole", "minivet", "fantail", "robin", "prinia", "cisticola"],
  ],
  mammals: [
    ["Common", "Lesser", "Greater", "Pygmy", "Spotted", "Striped", "Grey", "Red", "Black", "Long-eared", "Short-tailed", "Bushy-tailed", "Asian", "African", "Javan", "Hairy", "Least", "Mountain", "Forest", "Savanna"],
    ["shrew", "bat", "mouse", "rat", "squirrel", "vole", "gerbil", "hare", "mongoose", "genet", "civet", "duiker", "gazelle", "monkey", "langur", "macaque", "dormouse", "hedgehog", "otter", "weasel"],
  ],
  reptiles: [
    ["Common", "Spotted", "Striped", "Brown", "Green", "Keeled", "Smooth", "Slender", "Banded", "Ornate", "Dwarf", "Giant", "Forest", "Sand", "Rock", "Mountain", "Island", "Red-tailed", "Blue-tailed", "Speckled"],
    ["skink", "gecko", "anole", "snake", "racer", "keelback", "viper", "lizard", "agama", "chameleon", "whiptail", "worm lizard", "terrapin", "tortoise", "turtle", "kukri snake", "wolf snake", "day gecko", "tree skink", "pit viper"],
  ],
  amphibians: [
    ["Common", "Spotted", "Striped", "Brown", "Green", "Golden", "Dwarf", "Forest", "Marsh", "Mountain", "Rough-skinned", "Painted", "Bush", "Stream", "Rice", "Ornate"],
    ["tree frog", "toad", "frog", "salamander", "newt", "caecilian", "reed frog", "rain frog", "puddle frog", "torrent frog", "narrow-mouthed frog", "litter frog"],
  ],
  dragonflies: [
    ["Common", "Scarlet", "Blue", "Black", "Ruby", "Amber", "Banded", "Variegated", "Little", "Great", "Pale", "Spotted", "Western", "Eastern", "Marsh", "Stream", "Forest"],
    ["darter", "skimmer", "dropwing", "bluet", "sprite", "threadtail", "hawker", "emperor", "clubtail", "jewel", "flutterer", "pondhawk", "glider", "dasher", "featherleg", "shadowdamsel"],
  ],
};
/** Where a generated species lives, to make names like "Himalayan spotted warbler". */
const PLACES = ["Javan", "Sulawesi", "Bornean", "Sumatran", "Himalayan", "Andean", "Malagasy", "Philippine", "Cape", "Sahel", "Congo", "Amazonian", "Pacific", "Indian", "Arabian", "Siberian", "Tibetan", "Mindanao", "Visayan", "Moluccan", "Ethiopian", "Atlantic", "Caribbean", "Patagonian", "Yunnan", "Taiwan", "Ryukyu", "Kalahari", "Usambara", "Albertine"];
/** Genera per group, for the generated species' scientific names. */
const GENERA: Record<string, string[]> = {
  birds: ["Acrocephalus", "Charadrius", "Calidris", "Sterna", "Otus", "Dendrocopos", "Emberiza", "Anthus", "Apus", "Garrulax", "Ficedula", "Rallina", "Ptilinopus", "Cinnyris", "Zosterops", "Lanius", "Turdus", "Pycnonotus", "Ploceus", "Lonchura", "Pericrocotus", "Dicrurus", "Rhipidura", "Prinia", "Cisticola", "Phylloscopus", "Megalaima", "Cettia", "Myzomela", "Pachycephala"],
  mammals: ["Crocidura", "Myotis", "Mus", "Rattus", "Funambulus", "Lepus", "Herpestes", "Cephalophus", "Macaca", "Trachypithecus", "Sorex", "Rhinolophus", "Pipistrellus", "Gerbillus", "Callosciurus", "Hipposideros", "Maxomys", "Tupaia"],
  reptiles: ["Lygosoma", "Hemidactylus", "Anolis", "Oligodon", "Lycodon", "Trimeresurus", "Calotes", "Cyrtodactylus", "Sphenomorphus", "Dendrelaphis", "Boiga", "Chamaeleo", "Trachylepis", "Ptyas", "Draco", "Eutropis"],
  amphibians: ["Rhacophorus", "Bufo", "Hylarana", "Microhyla", "Ichthyophis", "Leptobrachium", "Fejervarya", "Polypedates", "Hyperolius", "Pristimantis", "Plethodon", "Boana", "Kurixalus", "Odorrana"],
  dragonflies: ["Orthetrum", "Trithemis", "Ischnura", "Pseudagrion", "Anax", "Gomphus", "Rhyothemis", "Libellula", "Diplacodes", "Brachythemis", "Coenagrion", "Aeshna", "Sympetrum", "Agriocnemis", "Vestalis"],
};
const EPITHETS = ["minor", "major", "orientalis", "africanus", "occidentalis", "maculatus", "striatus", "nigriceps", "albogularis", "rufus", "olivaceus", "pallidus", "montanus", "silvaticus", "palustris", "insularis", "longicaudus", "cristatus", "aureus", "javanicus", "sinensis", "indicus", "gracilis", "robustus", "elegans", "fuscus", "viridis", "cinereus", "variegatus", "concolor", "everetti", "wallacii", "sumatranus", "celebensis", "temminckii", "hodgsoni", "blanfordi", "andersoni", "boulengeri", "smithii"];
/** The family a generated name's last word stands for, for its pack. */
const FAMILY_OF: Record<string, string> = {
  warbler: "Acrocephalidae", plover: "Charadriidae", sandpiper: "Scolopacidae", tern: "Laridae", gull: "Laridae", owl: "Strigidae",
  woodpecker: "Picidae", bunting: "Emberizidae", finch: "Fringillidae", pipit: "Motacillidae", swift: "Apodidae", lark: "Alaudidae",
  babbler: "Timaliidae", flycatcher: "Muscicapidae", rail: "Rallidae", crake: "Rallidae", dove: "Columbidae", parrot: "Psittacidae",
  sunbird: "Nectariniidae", "white-eye": "Zosteropidae", shrike: "Laniidae", thrush: "Turdidae", wren: "Troglodytidae", tit: "Paridae",
  cuckoo: "Cuculidae", nightjar: "Caprimulgidae", hawk: "Accipitridae", falcon: "Falconidae", bulbul: "Pycnonotidae", myna: "Sturnidae",
  weaver: "Ploceidae", waxbill: "Estrildidae", barbet: "Lybiidae", drongo: "Dicruridae", oriole: "Oriolidae", minivet: "Campephagidae",
  fantail: "Rhipiduridae", robin: "Muscicapidae", prinia: "Cisticolidae", cisticola: "Cisticolidae",
  shrew: "Soricidae", bat: "Vespertilionidae", mouse: "Muridae", rat: "Muridae", squirrel: "Sciuridae", vole: "Cricetidae", gerbil: "Muridae",
  hare: "Leporidae", mongoose: "Herpestidae", genet: "Viverridae", civet: "Viverridae", duiker: "Bovidae", gazelle: "Bovidae",
  monkey: "Cercopithecidae", langur: "Cercopithecidae", macaque: "Cercopithecidae", dormouse: "Gliridae", hedgehog: "Erinaceidae",
  otter: "Mustelidae", weasel: "Mustelidae",
  skink: "Scincidae", gecko: "Gekkonidae", anole: "Anolidae", snake: "Colubridae", racer: "Colubridae", keelback: "Natricidae", viper: "Viperidae",
  lizard: "Lacertidae", agama: "Agamidae", chameleon: "Chamaeleonidae", whiptail: "Teiidae", terrapin: "Geoemydidae", tortoise: "Testudinidae",
  turtle: "Geoemydidae",
  toad: "Bufonidae", frog: "Ranidae", salamander: "Plethodontidae", newt: "Salamandridae", caecilian: "Ichthyophiidae",
  darter: "Libellulidae", skimmer: "Libellulidae", dropwing: "Libellulidae", bluet: "Coenagrionidae", sprite: "Coenagrionidae",
  threadtail: "Platycnemididae", hawker: "Aeshnidae", emperor: "Aeshnidae", clubtail: "Gomphidae", jewel: "Chlorocyphidae",
  flutterer: "Libellulidae", pondhawk: "Libellulidae", glider: "Libellulidae", dasher: "Libellulidae", featherleg: "Platycnemididae",
  shadowdamsel: "Platystictidae",
};
/** A small deterministic random generator (mulberry32). */
function random(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

let built: { all: Sp[]; byKey: Map<string, Sp>; countries: Map<string, Sp[]> } | null = null;

/** The world, its lists and the sightings, made once. */
function world() {
  if (built) return built;
  const rnd = random(20261108);
  const curatedKeys = new Set<string>(CURATED.map((c) => c[0].toLowerCase()));
  const used = new Set<string>(curatedKeys);
  const all: Sp[] = [];
  let photo = 5000;
  // The egrets' own photos (event 1) stand in for the Little egret's sightings there.
  // (mock.ts: DSC03933 is photo 1, the frames after it are 4934 on.)
  const egretIds = [1, ...Array.from({ length: 11 }, (_, i) => 4934 + i)];

  const groupsOrder = DEX_GROUPS.slice(0, 5) as DexGroup[];
  for (const [g, group] of groupsOrder.entries()) {
    const curated = CURATED.filter((c) => c[4] === group);
    const size = WORLD_SIZES[g];
    // The curated ones sit spread through their group, the generated ones fill the rest.
    const at = new Map(curated.map((c, i) => [Math.floor(((i + 0.5) * size) / curated.length), c]));
    const [adjectives, nouns] = WORDS[group];
    for (let i = 0; i < size; i++) {
      const c = at.get(i);
      if (c) {
        all.push(curatedSp(c, group));
        continue;
      }
      // "Spotted warbler", else "Javan spotted warbler": a place in front when the plain one is taken.
      const pick = <T,>(list: T[]) => list[Math.floor(rnd() * list.length)];
      let name = "";
      for (let tries = 0; tries < 200 && (!name || used.has(name.toLowerCase())); tries++) {
        const plain = `${pick(adjectives)} ${pick(nouns)}`;
        name = tries < 3 ? plain : `${pick(PLACES)} ${plain.charAt(0).toLowerCase()}${plain.slice(1)}`;
      }
      used.add(name.toLowerCase());
      const genus = pick(GENERA[group]);
      all.push({
        key: name.toLowerCase(),
        name,
        scientific: `${genus} ${pick(EPITHETS)}`,
        family: null,
        order: null,
        group,
        names: null,
        order_: 0,
        number: null,
        worldObs: Math.floor(4000 * rnd() ** 4) + 1,
        packFamily: FAMILY_OF[name.split(" ").pop()!] ?? null,
        lists: new Map(),
        sightings: [],
      });
    }
  }
  // The unlisted and unmatched seen ones close their groups.
  for (const c of CURATED) if (!all.some((s) => s.key === c[0].toLowerCase())) all.push(curatedSp(c, c[4]));
  all.sort((a, b) => DEX_GROUPS.indexOf(a.group) - DEX_GROUPS.indexOf(b.group));
  all.forEach((s, i) => (s.order_ = i));

  // Each country's list: its curated species, then generated ones of each group.
  const countries = new Map<string, Sp[]>();
  for (const [code, sizes] of Object.entries(LIST_SIZES)) {
    const members = new Set<Sp>(all.filter((s) => s.lists.has(code)));
    for (const [g, group] of groupsOrder.entries()) {
      const pool = all.filter((s) => s.group === group && !s.lists.has(code) && !curatedKeys.has(s.key));
      let need = sizes[g] - [...members].filter((s) => s.group === group).length;
      const r = random(code.charCodeAt(0) * 31 + code.charCodeAt(1) + g);
      while (need > 0 && pool.length) {
        // A random one out of the pool: swapped with the last and popped.
        const i = Math.floor(r() * pool.length);
        [pool[i], pool[pool.length - 1]] = [pool[pool.length - 1], pool[i]];
        const s = pool.pop()!;
        // Generated species stay below the curated leaders of each list.
        s.lists.set(code, { num: 0, obs: Math.floor(1800 * r() ** 3) + 1 });
        members.add(s);
        need--;
      }
    }
    const list = [...members].sort((a, b) => a.order_ - b.order_);
    list.forEach((s, i) => (s.lists.get(code)!.num = i + 1));
    countries.set(code, list);
  }
  // World numbers: the listed ones (some country lists them) in field-guide order. The mock's
  // world has lists beyond its six countries, so every generated and curated species is listed,
  // except the Dimorphic egret and the keyword typed by hand.
  let number = 0;
  for (const s of all) {
    const unlisted = s.key === "dimorphic egret" || s.group === "other";
    if (!unlisted) s.number = ++number;
    s.worldObs = unlisted ? 0 : s.worldObs + [...s.lists.values()].reduce((t, l) => t + l.obs, 0);
  }

  function curatedSp(c: Curated, group: DexGroup): Sp {
    const [name, scientific, family, order, , names, lists, sightings] = c;
    const sp: Sp = {
      key: name.toLowerCase(),
      name,
      scientific,
      family,
      order,
      group,
      names,
      order_: 0,
      number: null,
      worldObs: 2000,
      packFamily: family,
      lists: new Map(Object.entries(lists).map(([code, obs]) => [code, { num: 0, obs }])),
      sightings: [],
    };
    for (const [event, count, keepers, stars, engine] of sightings) {
      const e = eventOf(event);
      for (let k = 0; k < count; k++) {
        const id = sp.key === "little egret" && event === 1 ? egretIds[k] : photo++;
        sp.sightings.push({
          photo: id,
          event,
          eventName: e.name,
          day: e.day,
          verdict: k < keepers ? "keep" : k % 3 === 2 ? "reject" : "undecided",
          stars: k < keepers ? Math.max(1, stars - k) : 0,
          inRejects: k % 7 === 6,
          byHand: !engine,
          code: e.code,
        });
      }
    }
    return sp;
  }

  built = { all, byKey: new Map(all.map((s) => [s.key, s])), countries };
  return built;
}

const seenIn = (s: Sp, scope: string) =>
  scope === "world" ? s.sightings.length > 0 : s.sightings.some((x) => x.code === (scope === "none" ? "" : scope));
const inScope = (s: Sp, scope: string) => (scope === "world" ? s.sightings : s.sightings.filter((x) => x.code === (scope === "none" ? "" : scope)));
const fold = (t: string) =>
  t
    .toLowerCase()
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "")
    .replace(/[\s'’\-]/g, "");

function rowOf(s: Sp, scope: string): DexRow {
  const here = inScope(s, scope);
  const seen = here.length > 0;
  const country = scope !== "world" && scope !== "none" ? s.lists.get(scope) : undefined;
  const best = [...here].sort(
    (a, b) =>
      (b.verdict === "keep" ? 2 : b.verdict === "undecided" ? 1 : 0) - (a.verdict === "keep" ? 2 : a.verdict === "undecided" ? 1 : 0) ||
      Number(a.inRejects) - Number(b.inRejects) ||
      b.stars - a.stars ||
      b.day.localeCompare(a.day),
  )[0];
  const elsewhere = seen ? [] : [...new Set(s.sightings.map((x) => (x.code ? COUNTRIES[x.code] : "No country")))].sort();
  const days = here.map((x) => x.day).sort();
  return {
    key: s.key,
    number: scope === "world" || scope === "none" ? s.number : (country?.num ?? null),
    name: s.name,
    scientific: s.scientific,
    family: s.family,
    group: s.group,
    names: s.names,
    seen,
    seenElsewhere: elsewhere,
    confirmed: here.some((x) => x.byHand),
    kept: here.some((x) => x.verdict === "keep"),
    stars: Math.max(0, ...here.map((x) => x.stars)),
    photos: here.length,
    best: best?.photo ?? null,
    firstDay: days[0] ?? null,
    lastDay: days[days.length - 1] ?? null,
    observations: scope === "none" ? null : scope === "world" ? (s.number !== null ? s.worldObs : null) : (country?.obs ?? null),
  };
}

function tallyOf(members: Sp[], seen: Sp[]): Tally {
  const known = new Set([...members, ...seen]);
  const groups = DEX_GROUPS.map((group) => ({
    group,
    seen: seen.filter((s) => s.group === group).length,
    known: [...known].filter((s) => s.group === group).length,
  })).filter((g) => g.known > 0);
  return { seen: seen.length, known: known.size, groups };
}

function check() {
  if (scenario === "dex-error") throw new Error("The country lists didn't load: reading bioclip-2.regions.json: The system cannot find the file specified. (os error 2)");
}

export function summary(): LifeSummary {
  check();
  const w = world();
  const seenAll = scenario === "dex-empty" ? [] : w.all.filter((s) => s.sightings.length > 0);
  const listed = w.all.filter((s) => s.number !== null);
  const places: Place[] = [];
  for (const code of new Set(EVENTS.filter((e) => e.code).map((e) => e.code))) {
    const visits = EVENTS.filter((e) => e.code === code);
    places.push({
      code,
      name: COUNTRIES[code],
      tally: tallyOf(w.countries.get(code) ?? [], seenAll.filter((s) => seenIn(s, code))),
      events: visits.length,
      lastDay: visits.map((e) => e.day).sort().pop() ?? null,
    });
  }
  places.sort((a, b) => (b.lastDay ?? "").localeCompare(a.lastDay ?? ""));
  const unplacedSeen = seenAll.filter((s) => seenIn(s, "none"));
  return {
    world: tallyOf(listed, seenAll),
    photos: seenAll.reduce((t, s) => t + s.sightings.length, 0),
    places,
    unplaced: unplacedSeen.length ? { tally: tallyOf([], unplacedSeen), events: EVENTS.filter((e) => !e.code).length } : null,
  };
}

export function page(q: DexQuery): DexPage {
  check();
  const w = world();
  const empty = scenario === "dex-empty";
  const isSeen = (s: Sp) => !empty && seenIn(s, q.scope);
  let items: Sp[];
  if (q.scope === "world") items = w.all.filter((s) => s.number !== null || (!empty && s.sightings.length > 0));
  else if (q.scope === "none") items = w.all.filter(isSeen);
  else if (w.countries.has(q.scope)) items = [...new Set([...w.all.filter(isSeen), ...(w.countries.get(q.scope) ?? [])])];
  else return { total: 0, rows: [] };
  const text = fold(q.text);
  items = items.filter((s) => {
    const seen = isSeen(s);
    if (q.show === "seen" && !seen) return false;
    if (q.show === "left" && seen) return false;
    if (q.group && s.group !== q.group) return false;
    if (q.confirmedOnly && seen && !inScope(s, q.scope).some((x) => x.byHand)) return false;
    if (q.newOnly && q.show === "left" && !empty && s.sightings.length > 0) return false;
    if (text) {
      const hay = [s.name, s.scientific, s.names?.fr, s.names?.zh, s.names?.pinyin].filter((x): x is string => !!x);
      if (!hay.some((h) => fold(h).includes(text))) return false;
    }
    return true;
  });
  const rows = new Map(items.map((s) => [s, rowOf(empty ? { ...s, sightings: [] } : s, q.scope)]));
  const num = (r: DexRow) => r.number ?? Infinity;
  items.sort((a, b) => {
    const [ra, rb] = [rows.get(a)!, rows.get(b)!];
    const first =
      q.sort === "observed"
        ? (rb.observations ?? -1) - (ra.observations ?? -1)
        : q.sort === "recent"
          ? (rb.lastDay ?? "").localeCompare(ra.lastDay ?? "")
          : q.sort === "name"
            ? ra.name.toLowerCase().localeCompare(rb.name.toLowerCase())
            : 0;
    return first || num(ra) - num(rb) || ra.name.toLowerCase().localeCompare(rb.name.toLowerCase());
  });
  return { total: items.length, rows: items.slice(q.offset, q.offset + q.limit).map((s) => rows.get(s)!) };
}

export function entry(key: string, scope = "world"): DexDetail | null {
  check();
  const w = world();
  const s = w.byKey.get(key.trim().toLowerCase()) ?? w.all.find((x) => x.scientific?.toLowerCase() === key.trim().toLowerCase());
  if (!s) return null;
  const sp = scenario === "dex-empty" ? { ...s, sightings: [] } : s;
  const places = summary().places;
  return {
    row: rowOf(sp, "world"),
    scopeRow: countryOf(scope) ? rowOf(sp, scope) : null,
    order: sp.order,
    class: CLASS[sp.group] || null,
    sightings: [...sp.sightings].sort((a, b) => b.day.localeCompare(a.day) || b.photo - a.photo).map(({ code: _, ...x }) => x),
    seenIn: [...new Set(sp.sightings.map((x) => x.code))]
      .map((code) => ({ code, name: code ? COUNTRIES[code] : "No country" }))
      .sort((a, b) => (a.code === "" ? 1 : b.code === "" ? -1 : a.name.localeCompare(b.name))),
    livesIn: places
      .filter((p) => sp.lists.has(p.code))
      .map((p) => ({ code: p.code, name: p.name, observations: sp.lists.get(p.code)!.obs }))
      .sort((a, b) => b.observations - a.observations),
    guide: guideOf(s, scope),
    pack: packOf(sp, countryOf(scope) ?? "world") ?? packOf(sp, "world"),
  };
}

// ----- The packs ----------------------------------------------------------------------

/** Packs written for the mock's birds and mammals: [title, group, families]. */
const PACKS: [string, DexGroup, string[]][] = [
  ["Ducks, geese and swans", "birds", ["Anatidae"]],
  ["Grebes and loons", "birds", ["Podicipedidae"]],
  ["Storks, ibises and flamingos", "birds", ["Ciconiidae", "Threskiornithidae", "Phoenicopteridae"]],
  ["Herons and egrets", "birds", ["Ardeidae"]],
  ["Pelicans, cormorants and gannets", "birds", ["Phalacrocoracidae"]],
  ["Birds of prey", "birds", ["Accipitridae", "Falconidae", "Sagittariidae"]],
  ["Owls", "birds", ["Strigidae"]],
  ["Nightjars and frogmouths", "birds", ["Caprimulgidae"]],
  ["Cranes, rails and coots", "birds", ["Gruidae", "Rallidae"]],
  ["Waders", "birds", ["Scolopacidae", "Charadriidae", "Recurvirostridae"]],
  ["Gulls, terns and auks", "birds", ["Laridae"]],
  ["Pigeons and doves", "birds", ["Columbidae"]],
  ["Parrots", "birds", ["Psittacidae"]],
  ["Cuckoos and turacos", "birds", ["Cuculidae"]],
  ["Swifts and swallows", "birds", ["Apodidae"]],
  ["Kingfishers", "birds", ["Alcedinidae"]],
  ["Bee-eaters, rollers and hoopoes", "birds", ["Coraciidae"]],
  ["Toucans and barbets", "birds", ["Lybiidae"]],
  ["Woodpeckers", "birds", ["Picidae"]],
  ["Shrikes, drongos and orioles", "birds", ["Laniidae", "Dicruridae", "Oriolidae", "Campephagidae"]],
  ["Monarchs and fantails", "birds", ["Rhipiduridae"]],
  ["Crows and jays", "birds", ["Corvidae"]],
  ["Tits, nuthatches and treecreepers", "birds", ["Paridae"]],
  ["Larks, pipits and wagtails", "birds", ["Alaudidae", "Motacillidae"]],
  ["Bulbuls", "birds", ["Pycnonotidae"]],
  ["Warblers", "birds", ["Acrocephalidae", "Cettiidae", "Cisticolidae"]],
  ["Babblers and white-eyes", "birds", ["Timaliidae", "Zosteropidae"]],
  ["Wrens and dippers", "birds", ["Troglodytidae"]],
  ["Starlings and mockingbirds", "birds", ["Sturnidae"]],
  ["Thrushes and waxwings", "birds", ["Turdidae"]],
  ["Flycatchers and chats", "birds", ["Muscicapidae"]],
  ["Sunbirds and flowerpeckers", "birds", ["Nectariniidae"]],
  ["Sparrows, weavers and waxbills", "birds", ["Passeridae", "Ploceidae", "Estrildidae"]],
  ["Finches and buntings", "birds", ["Fringillidae", "Emberizidae"]],
  ["Wild cats", "mammals", ["Felidae"]],
  ["Weasels, otters and raccoons", "mammals", ["Mustelidae"]],
  ["Hyenas, mongooses and civets", "mammals", ["Herpestidae", "Viverridae"]],
  ["Elephants, rhinos and hippos", "mammals", ["Elephantidae", "Hippopotamidae"]],
  ["Giraffes, zebras and camels", "mammals", ["Giraffidae", "Equidae"]],
  ["Antelopes, cattle and wild goats", "mammals", ["Bovidae"]],
  ["Deer and wild pigs", "mammals", ["Cervidae", "Suidae"]],
  ["Monkeys and apes", "mammals", ["Cercopithecidae"]],
  ["Rabbits, pikas and hyraxes", "mammals", ["Leporidae"]],
  ["Squirrels and dormice", "mammals", ["Sciuridae", "Gliridae"]],
  ["Beavers, porcupines and cavies", "mammals", ["Myocastoridae"]],
  ["Mice, rats and voles", "mammals", ["Muridae", "Cricetidae"]],
  ["Shrews, moles and hedgehogs", "mammals", ["Soricidae", "Erinaceidae"]],
  ["Bats", "mammals", ["Vespertilionidae"]],
];
/** The list's packs in order: those written, then one per family of the other groups. */
let packList: { id: string; title: string; group: DexGroup; families: string[] }[] | null = null;
function allPacks() {
  if (!packList) {
    packList = PACKS.map(([title, group, families]) => ({ id: title.toLowerCase().replace(/[^a-z]+/g, "-"), title, group, families }));
    for (const s of world().all)
      if (s.packFamily && !packList.some((p) => p.families.includes(s.packFamily!)))
        packList.push({ id: s.packFamily.toLowerCase(), title: s.packFamily, group: s.group, families: [s.packFamily] });
  }
  return packList;
}

/** Each country's regular species: the top 99 percent of its group's observations, from 5 up. */
let regulars: Map<string, Set<Sp>> | null = null;
function regularIn(s: Sp, scope: string): boolean {
  if (!regulars) {
    regulars = new Map();
    for (const [code, list] of world().countries) {
      const set = new Set<Sp>();
      for (const group of DEX_GROUPS) {
        const of = list.filter((x) => x.group === group).sort((a, b) => b.lists.get(code)!.obs - a.lists.get(code)!.obs);
        const total = of.reduce((t, x) => t + x.lists.get(code)!.obs, 0);
        let run = 0;
        const last = of.find((x) => (run += x.lists.get(code)!.obs) * 100 >= total * 99);
        const from = Math.max(5, last?.lists.get(code)!.obs ?? 0);
        for (const x of of) if (x.lists.get(code)!.obs >= from) set.add(x);
      }
      regulars.set(code, set);
    }
  }
  return scope === "world" ? [...regulars.values()].some((set) => set.has(s)) : regulars.get(scope)!.has(s);
}

/** The scope's species of each pack: its list and those seen there. */
function packMembers(scope: string): Map<string, Sp[]> {
  const out = new Map<string, Sp[]>();
  if (scope !== "world" && !countryOf(scope)) return out;
  const pack = new Map(allPacks().flatMap((p) => p.families.map((f) => [f, p.id] as const)));
  for (const s of world().all) {
    if (!s.packFamily || !(listedIn(s, scope) || (seenAnywhere(s) && seenIn(s, scope)))) continue;
    const id = pack.get(s.packFamily)!;
    out.set(id, [...(out.get(id) ?? []), s]);
  }
  return out;
}

const packRow = (s: Sp, scope: string) => rowOf(scenario === "dex-empty" ? { ...s, sightings: [] } : s, scope);

function packView(id: string, members: Sp[], scope: string): DexPack | null {
  const p = allPacks().find((x) => x.id === id)!;
  const rows = members.map((s) => ({ row: packRow(s, scope), regular: regularIn(s, scope) }));
  const regular = rows.filter((r) => r.regular);
  const got = rows.filter((r) => r.row.seen);
  if (regular.length === 0 && got.length === 0) return null;
  return {
    ...p,
    scope,
    regular: regular.length,
    collected: regular.filter((r) => r.row.seen).length,
    rare: rows.length - regular.length,
    rareCollected: got.filter((r) => !r.regular).length,
    gold: got.filter((r) => r.row.kept).length,
    best: got
      .sort((a, b) => Number(b.row.kept) - Number(a.row.kept))
      .slice(0, 3)
      .map((r) => r.row.best!),
  };
}

export function packs(scope: string): DexPack[] {
  check();
  const members = packMembers(scope);
  return allPacks()
    .map((p) => (members.has(p.id) ? packView(p.id, members.get(p.id)!, scope) : null))
    .filter((p): p is DexPack => p !== null);
}

export function pack(scope: string, id: string): DexPackCards | null {
  check();
  const members = packMembers(scope).get(id);
  const view = members && packView(id, members, scope);
  if (!view) return null;
  return {
    pack: view,
    families: view.families
      .map((family) => ({ family, rows: members.filter((s) => s.packFamily === family && regularIn(s, scope)).map((s) => packRow(s, scope)) }))
      .filter((f) => f.rows.length > 0),
    rare: members.filter((s) => !regularIn(s, scope)).map((s) => packRow(s, scope)),
  };
}

function packOf(s: Sp, scope: string): DexPack | null {
  const p = allPacks().find((x) => x.families.includes(s.packFamily ?? ""));
  const members = p && packMembers(scope).get(p.id);
  return members ? packView(p.id, members, scope) : null;
}

// ----- The species guide ------------------------------------------------------------------------

/** "Genus species", casefolded: a subspecies counts for its species. */
const speciesKey = (scientific: string) => scientific.trim().split(/\s+/).slice(0, 2).join(" ").toLowerCase();

let bySci: Map<string, Sp> | null = null;
/** The entry a scientific name belongs to: a curated one before a generated one, whose made-up
 * names can repeat a real one ("Pycnonotus sinensis"). */
function entryOf(scientific: string): Sp | undefined {
  if (!bySci) {
    bySci = new Map();
    for (const s of world().all) {
      const k = s.scientific?.toLowerCase();
      if (k && (!bySci.has(k) || s.family !== null)) bySci.set(k, s);
    }
  }
  return bySci.get(speciesKey(scientific));
}

/** A country with a list, else null (the world, No country, or an unknown code). */
const countryOf = (scope: string) => (world().countries.has(scope) ? scope : null);
const listedIn = (s: Sp, scope: string) => (countryOf(scope) ? s.lists.has(scope) : s.number !== null);
const seenAnywhere = (s: Sp) => scenario !== "dex-empty" && s.sightings.length > 0;
const noteOf = (s: Sp | undefined) => (s?.scientific ? NOTES[s.scientific.toLowerCase()] : undefined);
const appliesIn = (g: MockGroup, code: string) => g.where.length === 0 || g.where.includes(code);
/** A region's groups before those for everywhere, each kind by id, as the engine gives them. */
const groupOrder = (a: MockGroup, b: MockGroup) => Number(a.where.length === 0) - Number(b.where.length === 0) || a.id.localeCompare(b.id);
const groupsOf = (s: Sp) =>
  s.scientific ? GROUPS.filter((g) => g.members.some((m) => speciesKey(m.scientific) === s.scientific!.toLowerCase())).sort(groupOrder) : [];
/** No country lists it (its records are filed under another): it lives everywhere. */
const unlisted = (s: Sp) => s.number === null;

function member(s: Sp | undefined, scientific: string, line: string, scope: string, self: Sp | null, name?: string): MemberView {
  if (!s) return { key: null, name: name || scientific, names: null, scientific, group: "other", best: null, line, seen: false, here: false, this: false };
  const seen = seenAnywhere(s);
  return {
    key: s.key,
    name: name || s.name,
    names: s.names,
    scientific,
    group: s.group,
    best: seen ? rowOf(s, "world").best : null,
    line,
    seen,
    here: unlisted(s) || listedIn(s, scope),
    this: s === self,
  };
}

/** A member's line: the group's, else its first mark, else "". */
const lineOf = (m: MockGroup["members"][number], s: Sp | undefined) => m.line || NOTES[speciesKey(m.scientific)]?.marks[0] || noteOf(s)?.marks[0] || "";

function groupView(g: MockGroup, members: MemberView[]): GroupView {
  return {
    id: g.id,
    title: g.title,
    where: g.where.map((code) => ({ code, name: WHERE_NAMES[code] ?? COUNTRIES[code] ?? code })),
    tell: g.tell,
    mistake: g.mistake ?? null,
    remember: g.remember ?? null,
    members,
  };
}

/** Up to four of its genus, else its family, that the scope lists, most observed there first; with
 * fewer than four, those of the genus, then the family, that no country lists. */
function relatedOf(s: Sp, scope: string): MemberView[] {
  const w = world();
  const code = countryOf(scope);
  const candidates = code ? (w.countries.get(code) ?? []) : w.all;
  const observed = (x: Sp) => (code ? (x.lists.get(code)?.obs ?? 0) : x.worldObs);
  const genus = (x: Sp) => x.scientific?.split(" ")[0].toLowerCase() ?? null;
  const sameGenus = (x: Sp) => genus(s) !== null && genus(x) === genus(s);
  const sameFamily = (x: Sp) => !!s.family && x.family === s.family;
  const pick = (same: (x: Sp) => boolean) =>
    candidates
      .filter((x) => x !== s && listedIn(x, scope) && same(x))
      .sort((a, b) => observed(b) - observed(a) || a.order_ - b.order_)
      .slice(0, 4);
  let found = pick(sameGenus);
  if (found.length === 0) found = pick(sameFamily);
  for (const same of [sameGenus, sameFamily])
    for (const x of w.all.filter((x) => x !== s && unlisted(x) && same(x)).sort((a, b) => a.order_ - b.order_)) {
      if (found.length >= 4) break;
      if (!found.includes(x)) found.push(x);
    }
  return found.map((x) => member(x, x.scientific!, "", scope, s));
}

/** How to tell it in the scope: its marks, the groups that apply there (in a country: those for
 * everywhere or for it; elsewhere all of them), or else related species. */
function guideOf(s: Sp, scope: string): GuideView {
  const note = noteOf(s);
  const code = countryOf(scope);
  const groups = groupsOf(s)
    .filter((g) => !code || appliesIn(g, code))
    .map((g) =>
      groupView(
        g,
        g.members.map((m) => {
          const x = entryOf(m.scientific);
          return member(x, m.scientific, lineOf(m, x), scope, s, m.name);
        }),
      ),
    );
  return { marks: note?.marks ?? [], remember: note?.remember ?? null, groups, related: groups.length ? [] : relatedOf(s, scope) };
}

const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
const later = <T,>(ms: number, value: () => T) => new Promise<T>((done) => setTimeout(() => done(value()), ms));

/** About: Wikipedia's note after a moment. The species the checks open have their own; the other
 * curated ones a line made from their names; the generated ones no article. A refresh asks again. */
export function about(scientific: string, refresh: boolean): Promise<About> {
  if (scenario === "notes-loading") return new Promise(() => {});
  if (scenario === "notes-offline")
    return later(refresh ? 900 : 350, () => ({ note: null, missing: false, fetchedAt: null, offline: "Facts come from Wikipedia and need the internet once. They are kept after." }));
  // Wikipedia answered 429 (no account: about 500 requests an hour after a burst of about 20).
  if (scenario === "notes-slow")
    return later(refresh ? 900 : 350, () => ({ note: null, missing: false, fetchedAt: null, offline: "Wikipedia asked Pickadee to slow down. Try again in a minute." }));
  return later(refresh ? 900 : 450, () => {
    const k = speciesKey(scientific);
    const s = entryOf(scientific);
    const kept = WIKI[k];
    if (kept) return { note: kept, missing: false, fetchedAt: ago(60 * 24 * 12), offline: null };
    if (!s || !s.family) return { note: null, missing: true, fetchedAt: ago(60 * 24 * 3), offline: null };
    const lead = `The ${s.name.charAt(0).toLowerCase()}${s.name.slice(1)} (${s.scientific}) is a species of the family ${s.family}${s.order ? `, in the order ${s.order}` : ""}.`;
    return { note: wiki(s.name, s.names?.fr ?? null, s.names?.zh ?? null, "LC", [lead], []), missing: false, fetchedAt: ago(60 * 24 * 12), offline: null };
  });
}
