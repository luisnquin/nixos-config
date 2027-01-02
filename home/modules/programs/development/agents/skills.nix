{
  inputs,
  pkgs,
  ...
}: let
  inherit (inputs.agentic-flake.lib) mkSkill mkInlineSkill;
in {
  programs.agents = {
    enable = true;

    defaultScopes = ["common" "claude"];

    skills = with pkgs.agent-skills; [
      (mkInlineSkill {
          "nixgrep" = {
            description = "Find /nix/store paths by name with `nixgrep <search-term>`, covering a package's outputs, its .drv files and companion derivations such as go-modules. Use it instead of `ls /nix/store | grep`. Prints store basenames, one per line, without the /nix/store/ prefix.";
            tags = ["utils"];
            content = ''
              # Quick Reference

              $ nixgrep nao
              q0bfqrchwnip1n48idwmsblrqx3rds37-nao
              bsia93f0mzdrrdxigdmc48i9zcg2j4j7-nao-3.3.0
              298vl82bfm4939fd0clmw1m1hzid675j-nao-3.3.0-go-modules
              7gr2qa7saimqvnhl8nwgvlaf9fid25g9-nao-3.3.0-go-modules.drv
              rwajk54dm1wa3iqg0mahpv7bxhjyapfk-nao-3.3.0-go-modules.drv
            '';
          };
        } {
          plugins = ["nixgrep"];
        })
      (mkInlineSkill {
          "phone-skill" = {
            description = "Drive Android phones, emulators (AVDs) and iOS simulators, local or on a remote Mac like rose, with the `phone` CLI instead of raw adb, emulator, avdmanager, xcrun simctl or ssh. Boot, pick a device, snapshot the screen, tap, swipe, type, wait, screenshot, record, install, launch, open deep links, reverse ports.";
            tags = ["mobile"];
            content = builtins.readFile ./skills/phone.md;
          };
        } {
          plugins = ["phone-skill"];
        })
      (mkSkill {src = ./skills;} {
        plugins = ["nix-hosts" "squad" "dev-flow"];
      })
      (vercel-labs.skills {
        plugins = [
          "find-skills"
        ];
      })
      (mkSkill {
          src = pkgs.fetchFromGitHub {
            owner = "mattpocock";
            repo = "skills";
            rev = "a4351dd7ce7ab86cc94a183efb05abaccbae2470";
            hash = "sha256-xlT2LL4Gv9zXXTTXCltqDv2tGnOB9XAIzkIaI+gjlbc=";
            rootDir = "skills/engineering";
          };
        } {
          plugins = [
            "improve-codebase-architecture"
            "codebase-design"
            "domain-modeling"
          ];
        })
      (mkSkill {
          src = pkgs.fetchFromGitHub {
            owner = "mattpocock";
            repo = "skills";
            rev = "a4351dd7ce7ab86cc94a183efb05abaccbae2470";
            hash = "sha256-8xDSNA3dk6AyfiKg8XAwmb9uQMqaCI4m8ERi4TBVQ28=";
            rootDir = "skills/productivity";
          };
        } {
          plugins = ["grilling"];
        })
      (mkSkill {src = pkgs.llm-agents.herdr.src;} {
        plugins = ["herdr"];
      })
      (mkSkill {src = {outPath = "${pkgs.llm-agents.rea}/lib/node_modules/rea-agents/skills";};} {
        plugins = ["reverse-engineer-anything"];
      })
      (mkSkill {src = pkgs.text-to-cad.skills;} {
        plugins = ["cad" "print3d"];
      })
      (mkSkill {
          src = pkgs.fetchFromGitHub {
            owner = "ciembor";
            repo = "agent-rules-books";
            rev = "893a88a6fce3a80c565bf39ac65021b43a8b2990";
            sha256 = "sha256-ZdYHWG/4ueNJXjUABAGU/AgzhS56eN5ZH5DU7YLlY3k=";
          };
        } {
          plugins = ["refactoring-guru"];
        })
      (mkSkill {
          src = pkgs.fetchFromGitHub {
            owner = "caldoai";
            repo = "skills";
            rev = "d5b68dace378219890d821adb3685538e2c69b04";
            hash = "sha256-rLNHCZ3Dhwo2lNQcXNsRU6GTsuUgq7bbWhiaNUFzmRc=";
            rootDir = "skills";
          };
        } {
          plugins = ["untangle-codebase"];
        })
      (mkSkill {
          src = pkgs.fetchFromGitHub {
            owner = "0xc000022070";
            repo = "skills";
            rev = "56dbac5fedc642fd30b68e1e6790cc3c13cbc3cd";
            sha256 = "sha256-vcUGgMfq0CdYmhb9u0wS/EXnyA7Ac+rSEA6tYvoumQY=";
          };
        } {
          plugins = [
            "android-firmware-lab"
            "jetson-nixos"
            "mobile-nixos-port"
            "commit"
            "ship"
            "socratic-debate"
            "counter-attack"
            "app-taste"
            "app-guidelines"
            "qa-fleet"
            "adversarial-tests"
            "nix-layout"
            "nix-patch"
            "nix-rebuild"
            "nix-triage"
            "nix-upgrade"
            "nix-infra"
            "optimize-deps"
            "upgrade-deps"
            "cleanup-disk"
            "sunat"
            "perl-scripting"
          ];
        })

      (mkSkill {
          src = pkgs.applyPatches {
            src = pkgs.fetchFromGitHub {
              owner = "leonxlnx";
              repo = "taste-skill";
              rev = "f6b76575f949707b4e3c37cd86cb44b0b98643e8";
              hash = "sha256-7w2pcrS5g3ACXiAoJL3oe+hiVy+aDmUnx3PxeRZ9rVg=";
            };
            # Claude runs the Stop hook in zsh, which joins the two fallback paths into
            # one word.
            postPatch = ''
              substituteInPlace skills/taste-skill/SKILL.md --replace-fail \
                ' ''${HOME:+"$HOME/.claude/skills/design-taste-frontend/scripts/gate.mjs" "$HOME/.agents/skills/design-taste-frontend/scripts/gate.mjs"}' \
                ' "$HOME/.agents/skills/design-taste-frontend/scripts/gate.mjs"'
            '';
          };
        } {
          plugins = ["taste-skill"];
          rename.taste-skill = "web-taste";
        })
    ];
  };
}
