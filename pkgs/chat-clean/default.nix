{lib}:
lib.fileset.toSource {
  root = ./plugin;
  fileset = lib.fileset.unions [
    ./plugin/.claude-plugin/plugin.json
    ./plugin/LICENSE
    ./plugin/hooks
    ./plugin/types
  ];
}
