# /// script
# requires-python = ">=3.11"
# ///
"""Tests what keeps run.py away from other VMs and other folders, without a host (`mise run guard-test`)."""

import unittest

import run

CONFIG = {"url": "https://host:8006", "node": "pve", "template": 100, "vm_ids": [101, 109], "pool": "tests"}
OURS = f"{run.PREFIX}1700000000"


class Host(run.Proxmox):
    """Records the changes that got through."""

    def __init__(self, vms, **config):
        self.vms, self.changed = vms, []
        config = CONFIG | config
        first, last = config["vm_ids"]
        self.ids, self.template, self.pool = range(first, last + 1), config["template"], config["pool"]
        self.node = f"/nodes/{config['node']}"

    def send(self, method, path, **data):
        if method != "GET":
            self.changed.append((method, path))
        elif path == "/cluster/resources":
            return [{"vmid": vm_id, **vm} for vm_id, vm in self.vms.items()]
        else:
            return self.vms[int(path.split("/")[4])]


class Guard(unittest.TestCase):
    def refused(self, host, method, path, **data):
        with self.assertRaises(run.VmError):
            host.call(method, path, **data)
        self.assertEqual(host.changed, [])

    def test_a_clone_of_its_own_can_be_changed(self):
        host = Host({101: {"name": OURS}})
        host.call("DELETE", "/nodes/pve/qemu/101")
        host.call("POST", "/nodes/pve/qemu/101/status/stop")
        self.assertEqual(len(host.changed), 2)

    def test_nothing_else_can(self):
        host = Host({100: {"name": OURS, "template": 1}, 101: {"name": "mail"}, 102: {}, 103: {"name": OURS, "template": 1}, 200: {"name": OURS}})
        for vm_id in host.vms:
            self.refused(host, "DELETE", f"/nodes/pve/qemu/{vm_id}")
            self.refused(host, "POST", f"/nodes/pve/qemu/{vm_id}/status/stop")

    def test_no_other_part_of_the_host_can(self):
        host = Host({101: {"name": OURS}})
        for path in ("/nodes/pve/storage/local", "/nodes/other/qemu/101", "/nodes/pve/lxc/101", "/access/users", "/nodes/pve/qemu/101/../100"):
            self.refused(host, "DELETE", path)

    def test_a_clone_is_made_only_in_its_own_place(self):
        host, path = Host({}), "/nodes/pve/qemu/100/clone"
        good = {"newid": 101, "name": OURS, "pool": "tests"}
        for bad in ({"newid": 200}, {"name": "mail"}, {"pool": "other"}):
            self.refused(host, "POST", path, **(good | bad))
        host.call("POST", path, **good)
        self.assertEqual(len(host.changed), 1)

    def test_only_clones_in_the_range_are_listed_for_deleting(self):
        host = Host({101: {"name": OURS}, 102: {"name": "mail"}, 200: {"name": OURS}})
        self.assertEqual([vm["vmid"] for vm in host.clones()], [101])

    def test_the_number_of_clones_has_a_limit(self):
        host = Host({101: {"name": OURS}, 102: {"name": OURS}})
        with self.assertRaisesRegex(run.VmError, "max_clones"):
            run.Vm(host, CONFIG, run.OUT / "test").clone()
        self.assertEqual(host.changed, [])

    def test_the_template_is_not_among_the_clones(self):
        with self.assertRaisesRegex(run.VmError, "template"):
            run.Proxmox(CONFIG | {"vm_ids": [100, 109]})


if __name__ == "__main__":
    unittest.main()
