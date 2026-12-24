require 'digest'
require 'fileutils'
require 'json'

module Corrections
  class << self
    attr_accessor :dir

    def open?
      Dir.exist?(dir)
    end

    def write(path, source)
      source = source.b
      source = source.gsub("\n".b, "\r\n".b) if Gem.win_platform?
      kept = kept(path)
      File.binwrite("#{kept}.part", "#{JSON.generate(File.expand_path(path))}\n".b + source)
      File.rename("#{kept}.part", kept)
      source.bytesize
    rescue StandardError
      FileUtils.rm_f([kept, "#{kept}.part"])
      raise
    end

    def read(path)
      File.binread(kept(path)).split("\n".b, 2).last
    rescue Errno::ENOENT
      nil
    end

    private

    def kept(path)
      File.join(dir, Digest::SHA1.hexdigest(File.expand_path(path)))
    end
  end

  class Target < File
    def self.write(path, source, *)
      Corrections.open? ? Corrections.write(path, source) : super
    end
  end

  class Source < File
    def self.read(path, *rest, **options)
      Corrections.read(path) || super(path, *rest, **options)
    end
  end

  module Util
    def replace_file_contents(path, contents)
      Corrections.open? ? Corrections.write(path, contents) : super
    end
  end
end

Corrections.dir = File.join(__dir__, 'corrected')
RuboCop::Cop::Team.const_set(:File, Corrections::Target)
RuboCop::Runner.const_set(:File, Corrections::Target)
RuboCop::AST::ProcessedSource.const_set(:File, Corrections::Source)
RuboCop::Util.singleton_class.prepend(Corrections::Util) if RuboCop::Util.respond_to?(:replace_file_contents)
