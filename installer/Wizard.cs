using Microsoft.Win32;
using System;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Markup;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using Forms = System.Windows.Forms;

internal sealed class Wizard
{
    const string SetupKey = @"Software\YiSuFrp\Setup";
    const string Client = "YiSuFrp.exe";
    static readonly Assembly Package = Assembly.GetExecutingAssembly();

    readonly Window window;
    readonly TextBox folder;
    readonly CheckBox desktop;
    readonly Button primary, cancel, remove;
    readonly string installed, product;
    bool busy, removing, finished, launch;

    [DllImport("msi.dll", CharSet = CharSet.Unicode)]
    static extern int MsiQueryProductState(string productCode);

    [STAThread]
    static int Main()
    {
        bool first;
        using (var mutex = new Mutex(true, @"Local\YiSuFrp.Setup", out first))
        {
            if (!first) {
                MessageBox.Show("安装向导已打开。", "YiSuFrp");
                return 1;
            }
            try {
                var app = new Application();
                return app.Run(new Wizard().window);
            } catch (Exception ex) {
                MessageBox.Show("无法打开安装向导。\n" + ex.GetBaseException().Message, "YiSuFrp");
                return 1;
            }
        }
    }

    T Control<T>(string name) where T : FrameworkElement
    {
        return (T)window.FindName(name);
    }

    static Stream Resource(string name)
    {
        return Package.GetManifestResourceStream(name);
    }

    public Wizard()
    {
        using (var stream = Resource("Wizard.xaml"))
            window = (Window)XamlReader.Load(stream);
        using (var stream = Resource("icon.png")) {
            var image = new BitmapImage();
            image.BeginInit();
            image.CacheOption = BitmapCacheOption.OnLoad;
            image.StreamSource = stream;
            image.EndInit();
            window.Icon = image;
            Control<Image>("Logo").Source = image;
        }
        Control<TextBlock>("Version").Text = "v" + Package.GetName().Version.ToString(3) + "  ·  Windows x64";
        Control<TextBlock>("Size").Text = "程序大小  " + Payload.Size;
        folder = Control<TextBox>("Folder");
        desktop = Control<CheckBox>("DesktopLink");
        primary = Control<Button>("Primary");
        cancel = Control<Button>("Cancel");
        remove = Control<Button>("Remove");
        using (var key = Registry.CurrentUser.OpenSubKey(SetupKey)) {
            Guid id;
            if (key != null && Guid.TryParse(key.GetValue("ProductCode") as string, out id)
                && MsiQueryProductState(id.ToString("B").ToUpperInvariant()) == 5) {
                product = id.ToString("B").ToUpperInvariant();
                installed = (key.GetValue("Directory") as string ?? "").TrimEnd('\\');
                desktop.IsChecked = key.GetValue("Desktop") != null;
            }
        }
        folder.Text = installed ?? Path.Combine(Environment.GetFolderPath(
            Environment.SpecialFolder.LocalApplicationData), "Programs", "YiSuFrp");
        folder.IsReadOnly = installed != null;
        Control<Button>("Browse").Visibility = installed == null ? Visibility.Visible : Visibility.Collapsed;
        folder.TextChanged += delegate { ClearError(); };
        Control<Button>("Browse").Click += delegate { Browse(); };
        Control<DockPanel>("TitleArea").MouseLeftButtonDown += delegate {
            if (Mouse.LeftButton == MouseButtonState.Pressed) window.DragMove();
        };
        Control<Button>("Minimize").Click += delegate { window.WindowState = WindowState.Minimized; };
        Control<Button>("Close").Click += delegate { window.Close(); };
        window.Closing += (s, e) => e.Cancel = busy;
        window.PreviewKeyDown += (s, e) => {
            if (e.Key == Key.Escape) { e.Handled = true; Cancel(); }
        };
        cancel.Click += delegate { Cancel(); };
        remove.Click += delegate { Configure(true); };
        primary.Click += async delegate { await Proceed(); };
        Configure(false);
    }

    void Browse()
    {
        using (var dialog = new Forms.FolderBrowserDialog()) {
            dialog.Description = "选择安装位置，程序会自动创建 YiSuFrp 子文件夹。";
            dialog.SelectedPath = folder.Text;
            if (dialog.ShowDialog() != Forms.DialogResult.OK) return;
            string path = dialog.SelectedPath;
            folder.Text = String.Equals(Path.GetFileName(path), "YiSuFrp", StringComparison.OrdinalIgnoreCase)
                ? path : Path.Combine(path, "YiSuFrp");
        }
    }

    void Cancel()
    {
        if (busy) return;
        if (removing && !finished) Configure(false);
        else window.Close();
    }

    void ShowPage(string title, string description)
    {
        Control<TextBlock>("Heading").Text = title;
        Control<TextBlock>("Description").Text = description;
    }

    void Configure(bool uninstall)
    {
        removing = uninstall;
        ClearError();
        remove.Visibility = installed != null && !removing ? Visibility.Visible : Visibility.Collapsed;
        desktop.Visibility = removing ? Visibility.Collapsed : Visibility.Visible;
        cancel.Content = removing ? "返回" : "取消";
        primary.Content = removing ? "确认卸载" : installed == null ? "开始安装" : "重新安装";
        primary.Background = removing ? new SolidColorBrush(Color.FromRgb(182,57,82))
                                      : (Brush)window.Resources["Purple"];
        if (removing)
            ShowPage("卸载客户端", "将移除程序和快捷方式，保留端口偏好与加密登录记录。如需删除登录信息，请先在客户端登录页点击「清除记录」。");
        else if (installed != null)
            ShowPage("管理客户端", "重新安装会更新程序文件，保留端口偏好和加密登录记录。");
    }

    void ClearError() { Control<TextBlock>("Error").Visibility = Visibility.Collapsed; }

    void Error(string message)
    {
        var text = Control<TextBlock>("Error");
        text.Text = message;
        text.Visibility = Visibility.Visible;
    }

    string Destination()
    {
        string path = folder.Text.Trim();
        if (path.Length < 3 || path[1] != ':' || path[2] != '\\' || path.IndexOf('"') >= 0
            || path.IndexOf(';') >= 0 || path.IndexOfAny(Path.GetInvalidPathChars()) >= 0)
            throw new IOException(@"请选择本地文件夹，例如 D:\Apps\YiSuFrp。");
        path = Path.GetFullPath(path).TrimEnd('\\');
        if (path.Length < 4 || path.Length > 220 || path.EndsWith(".") || File.Exists(path))
            throw new IOException("请选择有效的安装文件夹，路径长度不能超过 220 个字符。");
        if (installed == null && Directory.Exists(path)) {
            foreach (string entry in Directory.EnumerateFileSystemEntries(path))
                throw new IOException("该文件夹已有内容，请选择空文件夹或新建 YiSuFrp 文件夹。");
        }
        return path;
    }

    static bool Running(string directory)
    {
        foreach (string name in new [] {"YiSuFrp", "YiSuFrp-TUI", "frpc"}) {
            foreach (var p in Process.GetProcessesByName(name)) {
                using (p) {
                    try {
                        if (String.Equals(Path.GetDirectoryName(p.MainModule.FileName), directory,
                                          StringComparison.OrdinalIgnoreCase)) return true;
                    } catch (InvalidOperationException) { }
                      catch (System.ComponentModel.Win32Exception) { }
                }
            }
        }
        return false;
    }

    void SetBusy(bool value)
    {
        busy = value;
        Control<StackPanel>("Options").Visibility = value ? Visibility.Collapsed : Visibility.Visible;
        Control<StackPanel>("Progress").Visibility = value ? Visibility.Visible : Visibility.Collapsed;
        Control<Button>("Close").IsEnabled = cancel.IsEnabled = primary.IsEnabled = !value;
        remove.Visibility = Visibility.Collapsed;
    }

    async Task Proceed()
    {
        if (busy) return;
        if (finished) {
            if (launch) {
                try {
                    busy = true;
                    primary.IsEnabled = cancel.IsEnabled = false;
                    primary.Content = "启动中…";
                    ClearError();
                    using (var client = Process.Start(new ProcessStartInfo(Path.Combine(folder.Text, Client)) {
                        WorkingDirectory = folder.Text, UseShellExecute = false
                    })) {
                        if (await Task.Run(() => client.WaitForExit(1200)) && client.ExitCode != 0) {
                            Error("客户端启动后意外退出。请检查当前桌面是否支持 OpenGL 2.0 或更高版本。");
                            return;
                        }
                    }
                } catch (Exception) {
                    Error("无法启动客户端，请从安装目录打开 YiSuFrp.exe。");
                    return;
                } finally {
                    busy = false;
                    primary.IsEnabled = cancel.IsEnabled = true;
                    primary.Content = "启动客户端";
                }
            }
            window.Close();
            return;
        }
        ClearError();
        try {
            string path = Destination();
            if (Running(path)) {
                Error("客户端仍在运行，请退出桌面版和终端版后重试。");
                return;
            }
            folder.Text = path;
            bool shortcut = desktop.IsChecked == true;
            SetBusy(true);
            ShowPage(removing ? "正在卸载" : "正在安装", removing ? "正在移除程序文件和快捷方式…" : "正在部署客户端、FRP 组件和快捷方式…");
            primary.Content = removing ? "卸载中…" : "安装中…";
            int result = await Task.Run(() => RunInstaller(path, shortcut));
            if (result != 0 && result != 3010) {
                string reason = result == 1618 ? "Windows 正在安装其他程序，请稍后重试。"
                    : result == 1638 ? "检测到其他版本，请先在 Windows 设置中卸载现有版本。"
                    : "请检查目录写入权限和磁盘空间，退出客户端后重试。";
                throw new IOException(reason + "（错误码 " + result + "）");
            }
            SetBusy(false);
            finished = true;
            if (removing) {
                using (var run = Registry.CurrentUser.OpenSubKey(
                    @"Software\Microsoft\Windows\CurrentVersion\Run", true)) {
                    if (run != null && String.Equals(run.GetValue("YiSuFrp") as string,
                        "\"" + Path.Combine(path, Client) + "\"", StringComparison.OrdinalIgnoreCase))
                        run.DeleteValue("YiSuFrp", false);
                }
            }
            bool restart = result == 3010;
            Control<StackPanel>("Options").Visibility = Visibility.Collapsed;
            Control<Border>("Result").Visibility = Visibility.Visible;
            Control<TextBlock>("ResultText").Text = restart ? "请重新启动 Windows 使更改生效。"
                : removing ? "本地端口偏好和已保存的加密登录记录未被删除。" : path;
            ShowPage(removing ? "卸载完成" : "安装完成", removing ? "YiSuFrp 已从当前用户的应用列表移除。"
                : "首次连接需输入服务器地址和账号令牌，之后可自动登录。");
            primary.Background = (Brush)window.Resources["Purple"];
            primary.Content = removing || restart ? "完成" : "启动客户端";
            cancel.Visibility = removing || restart ? Visibility.Collapsed : Visibility.Visible;
            cancel.Content = "完成";
            launch = !removing && !restart;
        } catch (Exception ex) {
            SetBusy(false);
            Configure(removing);
            if (installed == null) ShowPage("安装客户端", "通过 127.0.0.1 和本地端口访问授权服务，无需安装虚拟网卡。");
            Error(ex.GetBaseException().Message);
        }
    }

    int RunInstaller(string path, bool shortcut)
    {
        // Windows Installer expects the original MSI filename when repairing a package.
        string staging = Path.Combine(Path.GetTempPath(), "YiSuFrp-" + Guid.NewGuid().ToString("N"));
        string msi = Path.Combine(staging, "YiSuFrp.msi");
        try {
            string command = "/x " + product;
            if (!removing) {
                Directory.CreateDirectory(staging);
                using (var input = Resource("Client.msi"))
                using (var output = new FileStream(msi, FileMode.CreateNew, FileAccess.Write))
                    input.CopyTo(output);
                command = "/i \"" + msi + "\" INSTALLDIR=\"" + path + "\" DESKTOPLINK=" + (shortcut ? "1" : "0");
            }
            if (!removing && product == Payload.ProductId)
                command += " REINSTALL=ALL REINSTALLMODE=amus";
            var start = new ProcessStartInfo(Path.Combine(Environment.SystemDirectory, "msiexec.exe"),
                command + " /qn /norestart") { UseShellExecute = false, CreateNoWindow = true };
            using (var process = Process.Start(start)) {
                process.WaitForExit();
                return process.ExitCode;
            }
        } finally {
            if (!removing) {
                try {
                    File.Delete(msi);
                    Directory.Delete(staging);
                } catch (IOException) { } catch (UnauthorizedAccessException) { }
            }
        }
    }
}
