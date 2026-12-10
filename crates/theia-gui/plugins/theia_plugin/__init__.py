"""Code Theia's plugins share. A plugin is a script next to this folder,
run with `uv run --script`, so Python finds this package beside it with
no setup. It uses only the standard library, so it never adds to a
plugin's dependencies.

- settings: the choices plugins remember, in plugins.toml
- programs: where programs such as hdrshot-cli are, asked for once
- prompt: questions in a terminal, answered with the arrow keys or typing
- terminal: opens a terminal for the questions when Theia runs a plugin
- result: tells Theia which files a plugin wrote, for Compare
"""
