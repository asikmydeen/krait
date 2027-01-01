using System;
using System.IO;
using System.Text.Json;
using System.Windows.Forms;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

sealed class SaanruWindow : Form
{
    // Existing app IDs keep their profile and localStorage origin.
    const string AppHost = "app.krait.invalid";
    const string ProfileRoot = "Krait";
    readonly WebView2 browser = new() { Dock = DockStyle.Fill };
    readonly string appId;

    internal SaanruWindow(string name, string id)
    {
        Text = name;
        appId = id;
        ClientSize = new System.Drawing.Size(1000, 660);
        Controls.Add(browser);
    }

    protected override async void OnShown(EventArgs args)
    {
        base.OnShown(args);
        try {
            string folder = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), ProfileRoot, appId, "WebView");
            var env = await CoreWebView2Environment.CreateAsync(null, folder);
            await browser.EnsureCoreWebView2Async(env);
            var web = browser.CoreWebView2;
            web.SetVirtualHostNameToFolderMapping(AppHost, Path.Combine(AppContext.BaseDirectory, "www"),
                CoreWebView2HostResourceAccessKind.DenyCors);
            web.Settings.AreHostObjectsAllowed = false;
            web.Settings.IsWebMessageEnabled = false;
            web.NewWindowRequested += (_, e) => e.Handled = true;
            web.NavigationStarting += (_, e) => {
                if (!Uri.TryCreate(e.Uri, UriKind.Absolute, out var uri) || uri.Scheme != "https" || uri.Host != AppHost)
                    e.Cancel = true;
            };
            browser.Source = new Uri($"https://{AppHost}/index.html");
        } catch (Exception error) {
            if (IsDisposed || Disposing) return;
            Environment.ExitCode = 1;
            MessageBox.Show(this, error.Message, Text, MessageBoxButtons.OK, MessageBoxIcon.Error);
            Close();
        }
    }
}

static class Program
{
    [STAThread]
    static void Main()
    {
        ApplicationConfiguration.Initialize();
        using var app = JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "app.json")));
        Application.Run(new SaanruWindow(app.RootElement.GetProperty("name").GetString()!,
                                       app.RootElement.GetProperty("id").GetString()!));
    }
}
