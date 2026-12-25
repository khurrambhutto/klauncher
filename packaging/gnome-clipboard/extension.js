import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

// Avoid modifying shared GNOME Shell prototypes with Gio._promisify.
function request(object, method, ...args) {
    return new Promise((resolve, reject) => {
        object[method + '_async'](...args, (source, result) => {
            try {
                resolve(source[method + '_finish'](result));
            } catch (error) {
                reject(error);
            }
        });
    });
}

export default class Clipboard extends Extension {
    enable() {
        this._selection = global.display.get_selection();
        this._signal = this._selection.connect('owner-changed', (_, type, owner) => {
            if (type !== Meta.SelectionType.SELECTION_CLIPBOARD)
                return;
            this._pending?.cancel();
            if (owner)
                this._offer(owner.get_mimetypes(), global.display.focus_window?.get_wm_class() ?? '');
        });
        this._offer([], '');
    }

    disable() {
        this._selection.disconnect(this._signal);
        this._pending?.cancel();
        this._selection = null;
    }

    async _offer(types, source) {
        const cancel = new Gio.Cancellable();
        this._pending = cancel;
        const path = GLib.build_filenamev([GLib.get_user_runtime_dir(), 'klauncher', 'clipboard.sock']);
        const client = new Gio.SocketClient({timeout: 3});
        let connection;
        try {
            connection = await request(client, 'connect', new Gio.UnixSocketAddress({path}), cancel);
            const out = connection.get_output_stream();
            const header = new TextEncoder().encode(JSON.stringify([source, types]) + '\n');
            await request(out, 'write_all', header, GLib.PRIORITY_DEFAULT, cancel);
            const input = new Gio.DataInputStream({base_stream: connection.get_input_stream()});
            const [line] = await request(input, 'read_line', GLib.PRIORITY_DEFAULT, cancel);
            if (!line || cancel.is_cancelled())
                return;
            const mime = new TextDecoder().decode(line);
            if (!types.includes(mime))
                return;
            const maxBytes = (mime === 'image/png' ? 10 : 1) * 1024 * 1024;
            const buffer = Gio.MemoryOutputStream.new_resizable();
            await request(this._selection, 'transfer', Meta.SelectionType.SELECTION_CLIPBOARD,
                mime, maxBytes + 1, buffer, cancel);
            buffer.close(null);
            if (buffer.get_data_size() <= maxBytes)
                await request(out, 'write_all', buffer.steal_as_bytes().get_data(), GLib.PRIORITY_DEFAULT, cancel);
        } catch {
            // The launcher may be stopped or the selection replaced mid-transfer.
        } finally {
            connection?.close_async(GLib.PRIORITY_DEFAULT, null, null);
        }
    }
}
