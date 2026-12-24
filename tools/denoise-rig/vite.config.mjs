// The denoise rig (see README.md): serves this folder's page, the app's viewer modules, and the
// frames dumped into data\dev\denoise-rig. POST /save?name=<file> writes the body into
// data\dev\denoise-rig\out.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(HERE, "..", "..");
const DATA = path.join(REPO, "data", "dev", "denoise-rig");

export default {
  root: HERE,
  publicDir: DATA,
  server: {
    port: 1431,
    strictPort: true,
    host: "127.0.0.1",
    fs: { allow: [REPO] },
  },
  plugins: [
    {
      name: "save",
      configureServer(server) {
        server.middlewares.use("/save", (req, res) => {
          const name = path.basename(new URL(req.url, "http://x").searchParams.get("name") ?? "out.bin");
          const chunks = [];
          req.on("data", (c) => chunks.push(c));
          req.on("end", () => {
            fs.mkdirSync(path.join(DATA, "out"), { recursive: true });
            fs.writeFileSync(path.join(DATA, "out", name), Buffer.concat(chunks));
            res.end("ok");
          });
        });
      },
    },
  ],
};
