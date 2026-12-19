# Python client (source preview)

Zero-dependency subprocess wrapper for an installed `brain` CLI. This package is not published to PyPI.

From the root of a local checkout, with the Python environment of your choice active:

```sh
python -m pip install ./sdks/python
```

```python
from brain_memory import BrainClient

client = BrainClient(cwd="/path/to/git/project")
client.init()
client.remember("Use SQLite for local storage.", kind="decision")
print(client.recall("SQLite"))
```

See the implementation for supported methods. All data and scope behavior are handled by the installed native binary.
