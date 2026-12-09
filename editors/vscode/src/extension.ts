import { log } from 'console';
import * as fs from 'fs';
import * as path from 'path';
import * as vscode from 'vscode';
import {
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
  TransportKind,
} from 'vscode-languageclient/node';

let client: LanguageClient | undefined;
let output: vscode.OutputChannel | undefined;

/** A `ys-lsp` executable to try, in order. */
function serverCandidates(): string[] {
  const binaries =
    process.platform === 'win32' ? ['ys-lsp.exe', 'ys-lsp'] : ['ys-lsp'];
  const roots: string[] = [];
  for (const folder of vscode.workspace.workspaceFolders ?? []) {
    roots.push(folder.uri.fsPath);
  }
  // When the language server itself is opened as the workspace.
  const extensionDir = vscode.extensions.getExtension('ys-lang.ys-lang')
    ?.extensionPath;
  if (extensionDir) {
    roots.push(path.resolve(extensionDir, '..', '..', '..'));
  }

  const candidates: string[] = [];
  for (const root of roots) {
    for (const bin of binaries) {
      candidates.push(path.join(root, 'bin', bin));
      candidates.push(path.join(root, 'target', 'release', bin));
      candidates.push(path.join(root, 'target', 'debug', bin));
      candidates.push(path.join(root, 'ys-lsp', 'target', 'release', bin));
      candidates.push(path.join(root, 'ys-lsp', 'target', 'debug', bin));
      candidates.push(path.join(root, '..', 'ys-lsp', 'target', 'release', bin));
      candidates.push(path.join(root, '..', 'ys-lsp', 'target', 'debug', bin));
    }
  }
  return candidates;
}

function resolveServerPath(): string {
  const configured = vscode.workspace
    .getConfiguration('ys')
    .get<string>('serverPath');
  if (configured && configured.trim() !== '') {
    return configured.trim();
  }
  for (const candidate of serverCandidates()) {
    try {
      if (fs.existsSync(candidate)) {
        log(`Found ys-lsp executable: ${candidate} `);
        return candidate;
      }
    } catch {
      // ignore unreadable paths
    }
  }
  return 'ys-lsp'; // fall back to PATH
}

/** A `ys` executable (the debug adapter entry point) to try, in order. */
function ysCandidates(): string[] {
  const binaries = process.platform === 'win32' ? ['ys.exe', 'ys'] : ['ys'];
  const roots: string[] = [];
  for (const folder of vscode.workspace.workspaceFolders ?? []) {
    roots.push(folder.uri.fsPath);
  }
  const extensionDir = vscode.extensions.getExtension('ys-lang.ys-lang')
    ?.extensionPath;
  if (extensionDir) {
    roots.push(path.resolve(extensionDir, '..', '..', '..'));
  }
  const candidates: string[] = [];
  for (const root of roots) {
    for (const bin of binaries) {
      candidates.push(path.join(root, 'bin', bin));
      candidates.push(path.join(root, 'target', 'release', bin));
      candidates.push(path.join(root, 'target', 'debug', bin));
      candidates.push(path.join(root, 'ys', 'target', 'release', bin));
      candidates.push(path.join(root, 'ys', 'target', 'debug', bin));
      candidates.push(path.join(root, '..', 'ys', 'target', 'release', bin));
      candidates.push(path.join(root, '..', 'ys', 'target', 'debug', bin));
    }
  }
  return candidates;
}

function resolveYsPath(): string {
  const configured = vscode.workspace
    .getConfiguration('ys')
    .get<string>('executablePath');
  if (configured && configured.trim() !== '') {
    return configured.trim();
  }
  for (const candidate of ysCandidates()) {
    try {
      if (fs.existsSync(candidate)) {
        log(`Found ys executable: ${candidate} `);
        return candidate;
      }
    } catch {
      // ignore unreadable paths
    }
  }
  return 'ys'; // fall back to PATH
}

/** A bare name is looked up on PATH; a path is checked on disk. */
function isAvailable(exe: string): boolean {
  if (!exe.includes(path.sep)) {
    return true;
  }
  try {
    return fs.existsSync(exe);
  } catch {
    return false;
  }
}

/**
 * Log DAP traffic to the YS output channel when `ys.trace.dap` is enabled.
 * Editors swallow protocol problems silently, so this is the way to see what the
 * debugger and the adapter actually exchanged.
 */
function registerDapTracing(context: vscode.ExtensionContext): void {
  const enabled = (): boolean =>
    vscode.workspace.getConfiguration('ys').get<string>('trace.dap', 'off') !== 'off';

  context.subscriptions.push(
    vscode.debug.registerDebugAdapterTrackerFactory('ys', {
      createDebugAdapterTracker: () => {
        if (!enabled()) {
          return undefined;
        }
        const log = (line: string) => output?.appendLine(`[dap] ${line}`);
        log('session started');
        return {
          onWillReceiveMessage: (m) =>
            log(`--> ${m.command ?? m.type} ${JSON.stringify(m.arguments ?? {})}`.slice(0, 400)),
          onDidSendMessage: (m) => {
            if (m.type === 'event') {
              log(`<-- event ${m.event} ${JSON.stringify(m.body ?? {})}`.slice(0, 400));
            } else if (m.type === 'response') {
              log(
                `<-- response ${m.command} success=${m.success}${
                  m.message ? ` message=${m.message}` : ''
                }`,
              );
            } else {
              log(`<-- ${m.type}`.slice(0, 400));
            }
          },
          onError: (e) => log(`!! error ${String(e)}`),
          onExit: (code, signal) => log(`session exited code=${code} signal=${signal}`),
        };
      },
    }),
  );
}

function createClient(command: string): LanguageClient {
  const serverOptions: ServerOptions = {
    command,
    args: [],
    transport: TransportKind.stdio,
  };

  const clientOptions: LanguageClientOptions = {
    documentSelector: [{ scheme: 'file', language: 'ys' }],
    synchronize: {
      configurationSection: 'ys',
    },
    outputChannel: output,
  };

  return new LanguageClient(
    'ys-lsp',
    'YS Language Server',
    serverOptions,
    clientOptions,
  );
}

async function startClient(context: vscode.ExtensionContext): Promise<void> {
  const command = resolveServerPath();
  output?.appendLine(`Starting language server: ${command}`);

  client = createClient(command);
  try {
    await client.start();
    output?.appendLine('Language server started.');
  } catch (err) {
    client = undefined;
    const message =
      `Failed to start the YS language server (${command}). ` +
      `Build it with \`cargo build --release\` in the ys-lsp directory, ` +
      `or set "ys.serverPath".\n\n${String(err)}`;
    output?.appendLine(message);
    void vscode.window.showErrorMessage(message, 'Open Settings').then((choice) => {
      if (choice === 'Open Settings') {
        void vscode.commands.executeCommand(
          'workbench.action.openSettings',
          'ys.serverPath',
        );
      }
    });
  }
}

async function stopClient(): Promise<void> {
  if (client) {
    await client.stop();
    client = undefined;
  }
}

export async function activate(
  context: vscode.ExtensionContext,
): Promise<void> {
  output = vscode.window.createOutputChannel('YS Language Server');
  context.subscriptions.push(output);
  const version = (context.extension.packageJSON as { version?: string }).version ?? 'unknown';
  output.appendLine(`YS extension ${version} active`);

  context.subscriptions.push(
    vscode.commands.registerCommand('ys.restartServer', async () => {
      output?.show(true);
      await stopClient();
      await startClient(context);
      void vscode.window.showInformationMessage('YS language server restarted.');
    }),
  );

  // Debug adapter: run `ys dap` for launch sessions of type "ys".
  registerDapTracing(context);

  context.subscriptions.push(
    vscode.debug.onDidStartDebugSession((session) => {
      if (session.type !== 'ys') {
        return;
      }
      // Program output goes to the Debug Console, which stays blank until the
      // program prints or stops; say so up front.
      const program = session.configuration.program as string | undefined;
      const what = program ? path.basename(program) : 'program';
      vscode.debug.activeDebugConsole.appendLine(
        `YS: running ${what} — print/println output appears here`,
      );
    }),
  );

  context.subscriptions.push(
    vscode.debug.registerDebugAdapterDescriptorFactory('ys', {
      createDebugAdapterDescriptor: () => {
        const exe = resolveYsPath();
        if (!isAvailable(exe)) {
          throw new Error(
            `YS debugger: '${exe}' was not found. Build the interpreter ` +
              `(cargo build --release in the ys directory) or set the ` +
              `"ys.executablePath" setting.`,
          );
        }
        output?.appendLine(`Starting debug adapter: ${exe} dap`);
        return new vscode.DebugAdapterExecutable(exe, ['dap']);
      },
    }),
  );

  // Fill in a sensible program/cwd when launching without a full config.
  context.subscriptions.push(
    vscode.debug.registerDebugConfigurationProvider('ys', {
      resolveDebugConfiguration: (folder, config) => {
        const active = vscode.window.activeTextEditor;
        if (!config.program && active && active.document.languageId === 'ys') {
          config.program = active.document.uri.fsPath;
        }
        if (!config.cwd) {
          config.cwd = folder?.uri.fsPath ?? vscode.workspace.rootPath;
        }
        if (config.stopOnEntry === undefined) {
          config.stopOnEntry = false;
        }
        return config;
      },
    }),
  );

  context.subscriptions.push(
    vscode.commands.registerCommand('ys.debugFile', async () => {
      const active = vscode.window.activeTextEditor;
      if (!active || active.document.languageId !== 'ys') {
        void vscode.window.showErrorMessage('Open a YS file to debug first.');
        return;
      }
      const cwd =
        vscode.workspace.workspaceFolders?.[0]?.uri.fsPath ??
        path.dirname(active.document.uri.fsPath);
      await vscode.debug.startDebugging(vscode.workspace.workspaceFolders?.[0], {
        type: 'ys',
        request: 'launch',
        name: 'Debug YS file',
        program: active.document.uri.fsPath,
        cwd,
        stopOnEntry: false,
      });
    }),
  );

  // Restart when the server path setting changes.
  context.subscriptions.push(
    vscode.workspace.onDidChangeConfiguration(async (event) => {
      if (event.affectsConfiguration('ys.serverPath')) {
        await stopClient();
        await startClient(context);
      }
    }),
  );

  await startClient(context);
}

export async function deactivate(): Promise<void> {
  await stopClient();
}
