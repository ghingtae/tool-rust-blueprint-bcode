import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const BCODE = fileURLToPath(new URL(`../../bin/bcode${process.platform === "win32" ? ".exe" : ""}`, import.meta.url));

export function bcode() {
  let root;
  return {
    name: "bcode",
    apply: "build",
    configResolved(config) {
      root = config.root;
    },
    buildStart() {
      const run = spawnSync(BCODE, ["check", "--lang", "typescript", "--format", "build"], { cwd: root, encoding: "utf8", maxBuffer: Infinity });
      if (run.error) this.error(`구조를 검사하지 못했습니다. ${run.error.message}`);
      if (run.status === 0) return;
      // this.error 는 한 번만 부를 수 있다. 위반은 글에 모두 넣고, 도구가 데려갈 자리는 줄 번호가 있는 첫 위반이다.
      const [, file, line] = /^(.+):(\d+): error: /m.exec(run.stderr) ?? [];
      const loc = file && { file, line: Number(line), column: 0 };
      this.error({ message: `구조 검사를 통과하지 못했습니다.\n${run.stdout}${run.stderr}`, ...(loc && { loc }) });
    },
  };
}
