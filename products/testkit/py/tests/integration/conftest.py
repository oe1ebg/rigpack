"""The integration tier: every test here is marked, so that `-m "not integration"` leaves them out."""
import pytest


def pytest_collection_modifyitems(items):
    for item in items:
        if "/integration/" in str(item.fspath).replace("\\", "/"):
            item.add_marker(pytest.mark.integration)
