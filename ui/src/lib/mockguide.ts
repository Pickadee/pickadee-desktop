// The species guide in mock mode (plan species-guide): the seed's notes and look-alike groups as
// tools/guide/seed.json writes them (word for word), short Wikipedia-like notes for the species the
// checks open (written for the mock, not copied from Wikipedia). mockdex.ts sets them against its life list, with the same rules as the engine.

import type { Iucn, WikiNote } from "./api";

export interface MockNote {
  marks: string[];
  remember?: string;
}

/** The seed's notes, by casefolded "genus species". */
export const NOTES: Record<string, MockNote> = {
  "milvus migrans": {
    marks: [
      "Dull brown raptor with long wings angled at the wrist",
      "Shallow fork in the tail, which twists like a rudder as it steers",
      "In East Asia (the 'black-eared' form) a pale patch at the base of the primaries from below",
    ],
    remember: "Fork = kite, fan = buzzard, fingers = eagle.",
  },
  "milvus milvus": { marks: ["Rufous body and a deeply forked, orange-red tail", "Pale grey head; big white patches under the wing tips"] },
  "buteo buteo": {
    marks: [
      "Stocky, broad-winged and short-necked, with a short, rounded tail",
      "Soars with the wings in a shallow V; often a pale band across the breast",
      "Varies from almost black to almost white",
    ],
  },
  "hieraaetus pennatus": {
    marks: ["Buzzard-sized eagle in a pale or a dark form", "Head-on, two white 'landing lights' where the wings meet the body", "Square-ended tail, never forked"],
  },
  "circus aeruginosus": {
    marks: ["Quarters low over reeds with the wings raised in a V", "Long, narrow wings and a long tail with no fork", "Female chocolate brown with a creamy head and shoulders"],
  },
  "egretta garzetta": {
    marks: ["Slim white egret with a black bill and black legs", "Yellow feet, bright when it walks out of the water", "Two long plumes from the nape in breeding plumage"],
    remember: "Little egret wears golden slippers.",
  },
  "ardea alba": {
    marks: ["Heron-sized white egret with a very long, kinked neck", "Yellow bill (dark when breeding) and all-dark legs and feet", "The gape, the dark line of the mouth, runs back past the eye"],
    remember: "Great egret: the gape goes past the eye.",
  },
  "egretta intermedia": { marks: ["Mid-sized white egret with a yellow bill and dark legs", "The gape stops below the eye; the neck is shorter and S-shaped"] },
  "bubulcus ibis": {
    marks: ["Small, stocky white egret with a short yellow bill and a thick neck", "A 'jowl' of feathers under the bill; feeds in fields, near cattle", "Orange-buff crown, chest and back in breeding plumage"],
  },
  "bubulcus coromandus": {
    marks: ["Small, stocky white egret with a short yellow bill and a thick neck", "A 'jowl' of feathers under the bill; feeds in fields, near cattle", "Orange-buff head, throat and back in breeding plumage"],
  },
  "ardea cinerea": {
    marks: ["Big grey heron with a white neck and a black stripe over the eye", "Flies on slow, bowed wings with the neck folded back and the legs trailing"],
  },
};

export interface MockGroup {
  id: string;
  title: string;
  where: string[];
  /** `name`: the name birders use there, shown in place of the taxa's. */
  members: { scientific: string; name?: string; line?: string }[];
  tell: string[];
  mistake?: string;
  remember?: string;
}

/** The seed's look-alike groups. */
export const GROUPS: MockGroup[] = [
  {
    id: "neck-in-flight",
    title: "Herons or storks, cranes, spoonbills",
    where: [],
    members: [
      { scientific: "Ardea cinerea", line: "Neck folded back into the shoulders in flight" },
      { scientific: "Egretta garzetta", line: "Neck folded back, like every heron and egret" },
      { scientific: "Ciconia ciconia", line: "Neck stretched out; black flight feathers, red bill" },
      { scientific: "Platalea leucorodia", line: "Neck stretched out; all white, spoon-tipped bill" },
      { scientific: "Grus grus", line: "Neck stretched out; grey with a black-and-white head" },
    ],
    tell: [
      "In flight, look at the neck: herons and egrets fold it back into an S; storks, cranes, ibises and spoonbills fly with it stretched out.",
      "Standing, a crane shows a bushy 'bustle' of feathers over the tail; a heron doesn't.",
    ],
    remember: "Herons hunch their necks; storks, cranes and spoonbills stretch them.",
  },
  {
    id: "raptors-europe",
    title: "Kites, buzzards and eagles",
    where: ["FR", "ES"],
    members: [
      { scientific: "Milvus migrans", line: "Shallow fork that twists; dull brown" },
      { scientific: "Milvus milvus", line: "Deep orange-red fork; white under the wing tips" },
      { scientific: "Buteo buteo", line: "Short, round fan of a tail; wings in a shallow V" },
      { scientific: "Hieraaetus pennatus", line: "Square tail; white 'landing lights' on the shoulders" },
      { scientific: "Circus aeruginosus", line: "Long plain tail; glides low over reeds, wings in a V" },
    ],
    tell: [
      "Tail first: a fork that twists is a kite, a round fan is a buzzard, a square tail is an eagle or a harrier.",
      "Then the wings: kites hold long wings angled at the wrist; buzzards hold broad wings in a shallow V; true eagles are far bigger, with long 'fingered' tips.",
      "Then the colour: the Red kite is rufous with a bright, deep fork; the Black kite is dull brown with a shallow one.",
    ],
    mistake:
      "A Black kite fanning its tail looks square, like a buzzard: wait until it closes and twists it. A dark Booted eagle is often called a Black kite: look for the white shoulder spots.",
    remember: "Fork = kite, fan = buzzard, fingers = eagle.",
  },
  {
    id: "white-egrets-east-asia",
    title: "White egrets",
    where: ["CN", "HK", "TW", "JP", "KR", "VN", "TH", "KH", "MY", "SG", "LK"],
    members: [
      { scientific: "Egretta garzetta", line: "Black bill, black legs, yellow feet" },
      { scientific: "Ardea alba", line: "Biggest; long kinked neck; gape past the eye" },
      { scientific: "Egretta intermedia", name: "Intermediate egret", line: "Mid-sized; gape stops below the eye" },
      { scientific: "Bubulcus coromandus", line: "Small, stocky, short-billed; in fields" },
    ],
    tell: [
      "Feet first: only the Little egret has yellow feet on black legs.",
      "Then the gape, the line of the mouth: on a Great egret it runs back past the eye; on an Intermediate it stops below the eye.",
      "Then the neck: long and kinked (Great), shorter and S-shaped (Intermediate), short and thick (Cattle).",
    ],
    mistake: "In mixed flocks in Shenzhen and Hong Kong, every white egret gets called a Little egret. Count the yellow bills, then check the gape.",
    remember: "Little: golden slippers. Great: the gape goes past the eye.",
  },
  {
    id: "white-egrets-europe",
    title: "White egrets",
    where: ["FR", "ES"],
    members: [
      { scientific: "Egretta garzetta", line: "Black bill, black legs, yellow feet" },
      { scientific: "Ardea alba", line: "Big; yellow bill, dark feet, gape past the eye" },
      { scientific: "Bubulcus ibis", line: "Small and stocky; short yellow bill; in fields" },
    ],
    tell: [
      "Bill and feet first: the Little egret's bill is black and its feet yellow; the Great egret's bill is yellow and its feet dark.",
      "Then size and neck: the Great egret is the size of a Grey heron, with a long kinked neck; the Cattle egret is small and thick-necked.",
    ],
    mistake: "A distant Great egret taken for a Little egret: check the bill colour and the long neck.",
    remember: "Little egret wears golden slippers.",
  },
];

/** The groups' countries as the dex names them. */
export const WHERE_NAMES: Record<string, string> = {
  CN: "China",
  ES: "Spain",
  FR: "France",
  HK: "Hong Kong",
  JP: "Japan",
  KH: "Cambodia",
  KR: "South Korea",
  LK: "Sri Lanka",
  MY: "Malaysia",
  SG: "Singapore",
  TH: "Thailand",
  TW: "Taiwan",
  VN: "Vietnam",
};

export const wiki = (title: string, fr: string | null, zh: string | null, iucn: Iucn | null, lead: string[], description: string[], section: string | null = "Description"): WikiNote => ({
  title,
  url: `https://en.wikipedia.org/wiki/${title.replace(/ /g, "_")}`,
  lead,
  description,
  section: description.length ? section : null,
  iucn,
  frUrl: fr ? `https://fr.wikipedia.org/wiki/${encodeURIComponent(fr.replace(/ /g, "_"))}` : null,
  zhUrl: zh ? `https://zh.wikipedia.org/wiki/${encodeURIComponent(zh)}` : null,
});

/** Wikipedia's notes for the species the checks open; the other species of the mock get a short
 * one made from their names, and the generated ones none ("missing"). */
export const WIKI: Record<string, WikiNote> = {
  "milvus migrans": wiki(
    "Black kite",
    "Milan noir",
    "黑鸢",
    "LC",
    [
      "The black kite (Milvus migrans) is a medium-sized bird of prey of the family Accipitridae. It is often counted the most numerous raptor of its family in the world, although some of its populations have fallen sharply.",
      "Unlike most raptors it is an opportunist, taking small live prey, carrion and scraps, and it gathers in large numbers around towns, rubbish tips and grass fires. Birds of Europe and Central Asia migrate south for the winter; those of the tropics stay.",
    ],
    [
      "It is a little smaller than the red kite and has a less deeply forked tail, which shows best in flight. The plumage is dull brown above, with a paler, greyer head, and the long wings are held angled at the wrist.",
      "In flight it twists its tail constantly to steer. The black-eared form of East Asia is larger and shows a pale patch at the base of the primaries from below.",
    ],
  ),
  "egretta garzetta": wiki(
    "Little egret",
    "Aigrette garzette",
    "白鹭",
    "LC",
    [
      "The little egret (Egretta garzetta) is a small white heron of the family Ardeidae. It breeds in warm temperate and tropical wetlands across Europe, Africa, Asia and Australia, and has spread north in western Europe in recent decades.",
      "It hunts in shallow water, stirring up small fish and crustaceans with its feet, and nests in colonies, often with other herons.",
    ],
    [
      "The adult has all-white plumage, a slender black bill and long black legs that end in yellow feet. In the breeding season it grows two long, narrow plumes on the nape and lacy plumes on the back and breast.",
      "Some island forms, such as the birds of Indonesia, have darker feet.",
    ],
  ),
  "anas platyrhynchos": wiki(
    "Mallard",
    "Canard colvert",
    "绿头鸭",
    "LC",
    [
      "The mallard (Anas platyrhynchos) is a dabbling duck that breeds across the temperate and subtropical Americas, Eurasia and North Africa, and has been brought to many other places. It is the ancestor of most breeds of domestic duck.",
      "It lives on almost any wetland, from park ponds to estuaries, and feeds by dabbling at the surface or upending for plants and small animals.",
    ],
    [
      "The male has a glossy green head, a white collar, a purple-brown breast and a grey body; the female is mottled brown. Both show a blue speculum, the patch on the wing, edged with white.",
      "After the summer moult the male, in eclipse plumage, looks like the female but keeps its yellow bill; hers is orange and dark.",
    ],
  ),
  "egretta eulophotes": wiki(
    "Chinese egret",
    "Aigrette de Chine",
    "黄嘴白鹭",
    "VU",
    [
      "The Chinese egret (Egretta eulophotes) is a white egret of East Asia. It breeds on small offshore islands of Korea, China and the Russian Far East, and winters around the Philippines, Borneo and nearby coasts.",
      "It is classed as Vulnerable: plume hunting once emptied its colonies, and land reclamation now takes its tidal feeding grounds.",
    ],
    [
      "In breeding plumage it has an orange-yellow bill, black legs with yellow feet, blue facial skin and a shaggy crest. In winter the bill darkens and the legs turn greenish, and it is easily taken for a Little egret.",
    ],
  ),
  "ardea alba": wiki(
    "Great egret",
    "Grande Aigrette",
    "大白鹭",
    "LC",
    [
      "The great egret (Ardea alba) is a large white heron found across the warmer parts of the world. It hunts slowly in shallow water and wet fields, and nests in colonies in trees and reed beds.",
    ],
    [
      "It is almost as tall as a grey heron, with a long, kinked neck, a yellow bill that darkens in the breeding season, and black legs and feet. The gape line runs back behind the eye.",
    ],
  ),
};
